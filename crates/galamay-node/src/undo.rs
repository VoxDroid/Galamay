//! Undo (section 8): reverse `done` rows newest first, after checking that
//! every file is still exactly as Galamay left it.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::db::{OpRecord, Progress, Row};
use crate::durable::{
    copy_file_verified, place_dir_no_clobber, place_file_no_clobber, remove_file_forced,
    remove_temp, rename_retry, sync_parent, temp_in,
};
use crate::error::NodeError;
use crate::hash::{fingerprint, hash_file};
use crate::node::Inner;
use crate::ops::set_mtime;
use crate::paths::display;
use crate::text::{io_text, quote};
use crate::types::{Checkpoint, StepStatus, UndoFailure, UndoReport};

/// Why a row was not reversed: the path concerned and the reason.
type Refusal = (String, String);

fn refuse(p: &Path, reason: impl Into<String>) -> Refusal {
    (display(p), reason.into())
}

/// Finds the recorded path `p` on disk (section 8): every folder on the way
/// must exist and must not be a symlink or junction, and neither may `p`
/// itself. The filesystem decides which names match, so a folder whose name
/// changed only in case on a case-insensitive volume is still found. Returns
/// whether `p` exists.
pub(crate) fn location(p: &Path) -> Result<bool, String> {
    let parent = p
        .parent()
        .ok_or_else(|| "it has no parent folder".to_string())?;
    // Every folder from the top down, without the drive or share root.
    let mut folders: Vec<&Path> = parent
        .ancestors()
        .filter(|a| a.parent().is_some())
        .collect();
    folders.reverse();
    for dir in folders {
        match fs::symlink_metadata(dir) {
            Ok(m) if m.file_type().is_symlink() => {
                return Err(
                    "a folder on the way to it was replaced by a link, so Galamay did not touch it"
                        .into(),
                );
            }
            Ok(m) if m.is_dir() => {}
            Ok(_) => {
                return Err(format!(
                    "{} is no longer a folder, so Galamay did not touch it",
                    display(dir)
                ));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Err("the folder it was in no longer exists".into());
            }
            Err(e) => return Err(format!("Galamay could not check it ({})", io_text(&e))),
        }
    }
    match fs::symlink_metadata(p) {
        Ok(m) if m.file_type().is_symlink() => {
            Err("it was replaced by a link, so Galamay did not touch it".into())
        }
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("Galamay could not check it ({})", io_text(&e))),
    }
}

/// Puts back at `p` what an undo had set aside, and says where it is when
/// something else has taken its place.
fn put_back(aside: &Path, p: &Path, is_dir: bool, why: String) -> Refusal {
    let back = if is_dir {
        place_dir_no_clobber(aside, p)
    } else {
        place_file_no_clobber(aside, p)
    };
    match back {
        Ok(()) => refuse(p, why),
        Err(_) => refuse(
            p,
            format!(
                "{why}; it could not be put back in its place and is now {}",
                display(aside)
            ),
        ),
    }
}

impl Inner {
    /// Writes down the undone steps the journal could not take before. Until
    /// it does nothing more is changed: the next start would take a later
    /// change of the same file for a part of the undo.
    pub(crate) fn record_reversed(&mut self) -> Result<(), NodeError> {
        while let Some((row, note)) = self.reversed.last() {
            self.db.update(
                row.id,
                StepStatus::Undone,
                &row.record,
                None,
                note.as_deref(),
            )?;
            self.reversed.pop();
        }
        Ok(())
    }

    pub(crate) fn undo(&mut self, task: &str, step: Option<u32>) -> Result<UndoReport, NodeError> {
        if !self.db.task_exists(task)? {
            return Err(NodeError::UnknownTask(quote(task, 64)));
        }
        self.record_reversed()?;
        let rows = self.db.task_rows(task)?;
        let mut targets: Vec<Row> = match step {
            Some(n) => {
                // A call that changed several files is undone as one step.
                let found: Vec<Row> = rows
                    .into_iter()
                    .filter(|r| r.step == n || r.record.part_of() == Some(n))
                    .collect();
                if found.is_empty() {
                    return Err(NodeError::Invalid(format!(
                        "Task `{}` has no step {n}.",
                        quote(task, 64)
                    )));
                }
                found
            }
            None => rows
                .into_iter()
                .filter(|r| r.status == StepStatus::Done)
                .collect(),
        };
        targets.sort_by_key(|r| std::cmp::Reverse(r.step));
        let mut report = UndoReport {
            task: task.to_string(),
            restored: 0,
            failed: Vec::new(),
        };
        for row in targets {
            // A note records something that changed nothing, as does reading
            // a page: there is nothing to undo, and it is no failure.
            let read_only = matches!(&row.record, OpRecord::External { server, tool, .. }
                if server == crate::web::WEB_SERVER && ["fetch", "search"].contains(&tool.as_str()));
            if read_only || matches!(row.record, OpRecord::Note { .. }) {
                continue;
            }
            if row.status != StepStatus::Done {
                let path = row.record.paths().first().map(|p| display(Path::new(p)));
                report.failed.push(UndoFailure {
                    step: row.step,
                    path: path.unwrap_or_default(),
                    reason: match row.status {
                        StepStatus::Undone => "This step was already undone.".into(),
                        StepStatus::Failed => {
                            "This step did not change anything, so there is nothing to undo.".into()
                        }
                        _ => "This step is not finished, so it cannot be undone now.".into(),
                    },
                    kept: false,
                });
                continue;
            }
            if let OpRecord::External { tool, .. } = &row.record
                && tool == "chat.ask"
            {
                report.failed.push(UndoFailure {
                    step: row.step,
                    path: String::new(),
                    reason: "A question to another chat cannot be taken back.".into(),
                    kept: true,
                });
                continue;
            }
            if let OpRecord::External { server, tool, .. } = &row.record {
                report.failed.push(UndoFailure {
                    step: row.step,
                    path: String::new(),
                    reason: format!(
                        "A call to a connected server cannot be undone: {} on {}. Galamay puts back its own changes around it, not what the server did.",
                        crate::text::quote(tool, 64),
                        crate::text::quote(server, 32)
                    ),
                    kept: true,
                });
                continue;
            }
            if let OpRecord::Run { line, cwd, .. } = &row.record {
                report.failed.push(UndoFailure {
                    step: row.step,
                    path: display(Path::new(cwd)),
                    reason: format!(
                        "A command cannot be undone: {} ran in {}. Galamay puts back its own changes around it, not what the command changed.",
                        crate::text::quote(line, 200),
                        display(Path::new(cwd))
                    ),
                    kept: true,
                });
                continue;
            }
            if let Err(e) = self.record_reversed() {
                report.failed.push(UndoFailure {
                    step: row.step,
                    path: row.record.paths().first().map(|p| display(Path::new(p))).unwrap_or_default(),
                    reason: format!("Galamay could not record an earlier undo in its journal, so it did not undo this step. {e}"),
                    kept: false,
                });
                continue;
            }
            match self.undo_row(&row) {
                // Reversed. When that cannot be recorded the row stays as
                // one being undone, and the next start settles it.
                Ok(note) => {
                    let kept = self.db.update(
                        row.id,
                        StepStatus::Undone,
                        &row.record,
                        None,
                        note.as_deref(),
                    );
                    let said = match kept {
                        Ok(()) => {
                            report.restored += 1;
                            // Back at its place, and not gone from the other.
                            note
                        }
                        Err(e) => {
                            self.reversed.push((row.clone(), note));
                            Some(format!(
                                "It was undone, but Galamay could not record the undo in its journal ({e}). It checks this step again when it starts next."
                            ))
                        }
                    };
                    if let Some(reason) = said {
                        report.failed.push(UndoFailure {
                            step: row.step,
                            path: row
                                .record
                                .paths()
                                .first()
                                .map(|p| display(Path::new(p)))
                                .unwrap_or_default(),
                            reason,
                            kept: false,
                        });
                    }
                }
                Err((path, reason)) => {
                    let _ = self.db.update(
                        row.id,
                        StepStatus::Done,
                        &row.record,
                        None,
                        Some(&format!("Undo did not reverse this step: {reason}.")),
                    );
                    report.failed.push(UndoFailure {
                        step: row.step,
                        path,
                        reason: format!("{}.", first_upper(&reason)),
                        kept: false,
                    });
                }
            }
        }
        Ok(report)
    }

    fn mark(
        &self,
        row: &Row,
        status: StepStatus,
        progress: Option<&Progress>,
    ) -> Result<(), Refusal> {
        self.db
            .update(row.id, status, &row.record, progress, None)
            .map_err(|e| {
                (
                    row.record
                        .paths()
                        .first()
                        .map(|p| display(Path::new(p)))
                        .unwrap_or_default(),
                    format!("Galamay could not record the undo in its journal ({e})"),
                )
            })
    }

    /// Reverses one step; that it is done is for the caller to record. A note
    /// says what of it is left at the other place.
    fn undo_row(&mut self, row: &Row) -> Result<Option<String>, Refusal> {
        let done = match &row.record {
            OpRecord::Run { cwd, .. } => Err(refuse(Path::new(cwd), "a command cannot be undone")),
            OpRecord::External { server, .. } => Err(refuse(
                Path::new(server),
                "a call to a connected server cannot be undone",
            )),
            OpRecord::Note { .. } => Err(refuse(Path::new(""), "a note is not a change")),
            OpRecord::GitCommit { repo, .. } => Err(refuse(
                Path::new(repo),
                "Galamay cannot undo a commit; while it is the latest, git reset --soft HEAD~1 in the repository takes it back and keeps its changes",
            )),
            OpRecord::GitWorktree { path, .. } => Err(refuse(
                Path::new(path),
                "Galamay cannot undo a git worktree; git.worktree_remove takes a new one away, and a removed one leaves its branch behind",
            )),
            OpRecord::Extract {
                path, fingerprint, ..
            } => self.undo_extract(row, Path::new(path), fingerprint.as_deref()),
            OpRecord::Mkdir { created, .. } => self.undo_mkdir(row, created),
            OpRecord::WriteNew { path, hash, .. } => self.undo_created(row, Path::new(path), hash),
            OpRecord::Copy { to, hash, .. } => match hash {
                Some(h) => self.undo_created(row, Path::new(to), h),
                None => Err(refuse(
                    Path::new(to),
                    "the copy was never verified, so Galamay cannot tell whether it is safe to remove",
                )),
            },
            OpRecord::Overwrite {
                path,
                old_blob,
                old_mtime_ns,
                new_hash,
                ..
            } => self.undo_overwrite(row, Path::new(path), old_blob, *old_mtime_ns, new_hash),
            OpRecord::Move {
                from,
                to,
                is_dir,
                case_rename,
                fingerprint,
            } => {
                return self.undo_move(
                    row,
                    Path::new(from),
                    Path::new(to),
                    *is_dir,
                    *case_rename,
                    fingerprint.as_deref(),
                );
            }
            OpRecord::Delete {
                path,
                trash,
                is_dir,
                fingerprint,
                ..
            } => {
                return self.undo_delete(
                    row,
                    Path::new(path),
                    Path::new(trash),
                    *is_dir,
                    fingerprint.as_deref(),
                );
            }
        };
        done.map(|()| None)
    }

    fn undo_mkdir(&mut self, row: &Row, created: &[String]) -> Result<(), Refusal> {
        self.mark(row, StepStatus::Undoing, None)?;
        self.cp(Checkpoint::UndoPending);
        for d in created.iter().rev() {
            let d = PathBuf::from(d);
            let here = location(&d).map_err(|e| refuse(&d, e))?;
            if !here {
                continue; // already gone: nothing of the user's to protect
            }
            if !fs::symlink_metadata(&d).is_ok_and(|m| m.is_dir()) {
                return Err(refuse(&d, "it is no longer a folder, so it was kept"));
            }
            if fs::remove_dir(&d).is_err() {
                return Err(refuse(
                    &d,
                    "the folder is not empty: it holds things that were not undone or were added later, so it was kept",
                ));
            }
            sync_parent(&d);
        }
        self.cp(Checkpoint::UndoApplied);
        Ok(())
    }

    /// Reverses `fs.unzip`: removes the folder it made, if nothing in it
    /// changed since (same names, sizes and modified times).
    fn undo_extract(&mut self, row: &Row, p: &Path, print: Option<&str>) -> Result<(), Refusal> {
        if !location(p).map_err(|e| refuse(p, e))? {
            return Err(refuse(
                p,
                "it no longer exists, so there was nothing to undo",
            ));
        }
        let same = |d: &Path| {
            print.is_some() && crate::hash::fingerprint(d, true).ok().as_deref() == print
        };
        // A folder Galamay made has a folder above it.
        let Some(parent) = p.parent().filter(|_| same(p)) else {
            return Err(refuse(
                p,
                "files in it were changed, added or removed after Galamay extracted them, so it was kept",
            ));
        };
        let aside = temp_in(parent);
        self.mark(
            row,
            StepStatus::Undoing,
            Some(&Progress::Aside {
                aside: aside.to_string_lossy().into_owned(),
                temp: None,
                removing: false,
            }),
        )?;
        self.cp(Checkpoint::UndoPending);
        if let Err(e) = rename_retry(p, &aside) {
            return Err(refuse(
                p,
                format!("it could not be removed ({})", io_text(&e)),
            ));
        }
        if !same(&aside) {
            let why = "it changed while Galamay was undoing, so it was kept";
            return Err(put_back(&aside, p, true, why.into()));
        }
        let removing = Progress::Aside {
            aside: aside.to_string_lossy().into_owned(),
            temp: None,
            removing: true,
        };
        if let Err((_, why)) = self.mark(row, StepStatus::Undoing, Some(&removing)) {
            return Err(put_back(&aside, p, true, why));
        }
        let _ = crate::durable::remove_tree(&aside);
        sync_parent(p);
        self.cp(Checkpoint::UndoApplied);
        Ok(())
    }

    /// Reverses the creation of a file (fs.write of a new file, fs.copy).
    fn undo_created(&mut self, row: &Row, p: &Path, h: &str) -> Result<(), Refusal> {
        if !location(p).map_err(|e| refuse(p, e))? {
            return Err(refuse(
                p,
                "it no longer exists, so there was nothing to undo",
            ));
        }
        if !fs::symlink_metadata(p).is_ok_and(|m| m.is_file()) {
            return Err(refuse(p, "it is no longer a file, so it was kept"));
        }
        // A file Galamay wrote has a folder above it.
        let unchanged = hash_file(p).ok().as_deref() == Some(h);
        let Some(parent) = p.parent().filter(|_| unchanged) else {
            return Err(refuse(
                p,
                "it was changed after Galamay wrote it, so your version was kept",
            ));
        };
        let aside = temp_in(parent);
        self.mark(
            row,
            StepStatus::Undoing,
            Some(&Progress::Aside {
                aside: aside.to_string_lossy().into_owned(),
                temp: None,
                removing: false,
            }),
        )?;
        self.cp(Checkpoint::UndoPending);
        // Move it out of the way first, then check again: an edit that lands
        // in between is never lost.
        if let Err(e) = rename_retry(p, &aside) {
            return Err(refuse(
                p,
                format!("it could not be removed ({})", io_text(&e)),
            ));
        }
        if hash_file(&aside).ok().as_deref() != Some(h) {
            let why = "it changed while being undone, so your version was kept";
            return Err(put_back(&aside, p, false, why.into()));
        }
        if let Err(e) = remove_file_forced(&aside) {
            let why = format!("it could not be removed ({})", io_text(&e));
            return Err(put_back(&aside, p, false, why));
        }
        sync_parent(p);
        self.cp(Checkpoint::UndoApplied);
        Ok(())
    }

    fn undo_overwrite(
        &mut self,
        row: &Row,
        p: &Path,
        old_blob: &str,
        old_mtime_ns: Option<i64>,
        new_hash: &str,
    ) -> Result<(), Refusal> {
        if !location(p).map_err(|e| refuse(p, e))? {
            return Err(refuse(
                p,
                "it no longer exists, so the old content was not put back",
            ));
        }
        if hash_file(p).ok().as_deref() != Some(new_hash) {
            return Err(refuse(
                p,
                "it was changed after Galamay replaced it, so your version was kept",
            ));
        }
        // A file Galamay replaced has a folder above it.
        let (blob, parent) = self
            .blob_path(old_blob)
            .filter(|b| hash_file(b).ok().as_deref() == Some(old_blob))
            .and_then(|blob| p.parent().map(|parent| (blob, parent)))
            .ok_or_else(|| refuse(p, "the saved old content is missing or damaged"))?;
        let aside = temp_in(parent);
        let temp = temp_in(parent);
        self.mark(
            row,
            StepStatus::Undoing,
            Some(&Progress::Aside {
                aside: aside.to_string_lossy().into_owned(),
                temp: Some(temp.to_string_lossy().into_owned()),
                removing: false,
            }),
        )?;
        self.cp(Checkpoint::UndoPending);
        if let Err(e) = rename_retry(p, &aside) {
            return Err(refuse(
                p,
                format!("it could not be replaced ({})", io_text(&e)),
            ));
        }
        let put_back = |why: String| {
            remove_temp(&temp);
            put_back(&aside, p, false, why)
        };
        if hash_file(&aside).ok().as_deref() != Some(new_hash) {
            return Err(put_back(
                "it changed while being undone, so your version was kept".into(),
            ));
        }
        if let Err(e) = copy_file_verified(&blob, &temp, false, &|| {}) {
            return Err(put_back(format!(
                "the old content could not be written back ({})",
                io_text(&e)
            )));
        }
        if let Some(ns) = old_mtime_ns {
            let _ = set_mtime(&temp, ns);
        }
        if let Err(e) = place_file_no_clobber(&temp, p) {
            return Err(put_back(format!(
                "the old content could not be put back ({})",
                io_text(&e)
            )));
        }
        let _ = remove_file_forced(&aside);
        sync_parent(p);
        self.cp(Checkpoint::UndoApplied);
        Ok(())
    }

    fn undo_move(
        &mut self,
        row: &Row,
        from: &Path,
        to: &Path,
        is_dir: bool,
        case_rename: bool,
        fp: Option<&str>,
    ) -> Result<Option<String>, Refusal> {
        if !location(to).map_err(|e| refuse(to, e))? {
            return Err(refuse(to, "it is no longer where Galamay moved it"));
        }
        let Some(fp) = fp else {
            return Err(refuse(
                to,
                "Galamay could not fingerprint it after moving it, so it cannot tell whether it changed",
            ));
        };
        if fingerprint(to, is_dir).ok().as_deref() != Some(fp) {
            return Err(refuse(
                to,
                "it was changed after Galamay moved it, so it was left where it is",
            ));
        }
        let mut left = None;
        if case_rename {
            self.mark(row, StepStatus::Undoing, Some(&Progress::Rename))?;
            self.cp(Checkpoint::UndoPending);
            if let Err(e) = rename_retry(to, from) {
                return Err(refuse(
                    to,
                    format!("it could not be renamed back ({})", io_text(&e)),
                ));
            }
            sync_parent(from);
        } else {
            match location(from) {
                Ok(false) => {}
                Ok(true) => {
                    return Err(refuse(
                        from,
                        "something is at the original place, so Galamay did not move it back",
                    ));
                }
                Err(e) => return Err(refuse(from, e)),
            }
            self.mark(row, StepStatus::Undoing, Some(&Progress::Rename))?;
            self.cp(Checkpoint::UndoPending);
            left = self
                .relocate(row.id, StepStatus::Undoing, &row.record, to, from, is_dir)
                .map_err(|msg| refuse(to, format!("it could not be moved back ({msg})")))?;
        }
        self.cp(Checkpoint::UndoApplied);
        Ok(left)
    }

    fn undo_delete(
        &mut self,
        row: &Row,
        path: &Path,
        trash: &Path,
        is_dir: bool,
        fp: Option<&str>,
    ) -> Result<Option<String>, Refusal> {
        let Some(fp) = fp else {
            return Err(refuse(
                path,
                "Galamay could not fingerprint it in the trash, so it cannot tell whether it is intact",
            ));
        };
        if fingerprint(trash, is_dir).ok().as_deref() != Some(fp) {
            return Err(refuse(
                path,
                "the copy in Galamay's trash is missing or was changed",
            ));
        }
        match location(path) {
            Ok(false) => {}
            Ok(true) => {
                return Err(refuse(
                    path,
                    "something is at the original place, so the deleted item stays in Galamay's trash",
                ));
            }
            Err(e) => return Err(refuse(path, e)),
        }
        self.mark(row, StepStatus::Undoing, Some(&Progress::Rename))?;
        self.cp(Checkpoint::UndoPending);
        let left = self
            .relocate(
                row.id,
                StepStatus::Undoing,
                &row.record,
                trash,
                path,
                is_dir,
            )
            .map_err(|msg| refuse(path, format!("it could not be put back ({msg})")))?;
        // The folder of its own in the trash, which is empty now.
        let _ = trash.parent().map(fs::remove_dir);
        self.cp(Checkpoint::UndoApplied);
        Ok(left)
    }
}

fn first_upper(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn what_cannot_be_put_back_is_said_to_be_where_it_was_set_aside() {
        let tmp = tempfile::tempdir().unwrap();
        let (aside, p) = (tmp.path().join("aside"), tmp.path().join("p"));
        fs::write(&aside, "set aside").unwrap();
        fs::write(&p, "somebody else's").unwrap();
        for is_dir in [false, true] {
            let (path, reason) = put_back(&aside, &p, is_dir, "it was kept".into());
            assert_eq!(path, display(&p));
            assert!(
                reason
                    .starts_with("it was kept; it could not be put back in its place and is now "),
                "{reason}"
            );
            assert!(reason.ends_with(&display(&aside)), "{reason}");
        }
        assert_eq!(fs::read_to_string(&aside).unwrap(), "set aside");
        assert_eq!(fs::read_to_string(&p).unwrap(), "somebody else's");
    }

    #[test]
    fn a_reason_is_shown_with_a_capital_and_none_stays_none() {
        assert_eq!(first_upper("it was kept"), "It was kept");
        assert_eq!(first_upper(""), "");
    }

    /// Undo passes these over before it gets here; reversing one is refused
    /// all the same.
    #[test]
    fn what_is_not_a_change_of_the_disk_is_never_reversed() {
        let d = tempfile::tempdir().unwrap();
        let (node, _) = crate::Node::open(d.path().join("data")).unwrap();
        let mut inner = node.lock().unwrap();
        for (record, words) in [
            (
                OpRecord::Note { text: "n".into() },
                "a note is not a change",
            ),
            (
                OpRecord::External {
                    server: "s".into(),
                    tool: "t".into(),
                    arguments: "{}".into(),
                    end: None,
                },
                "a call to a connected server cannot be undone",
            ),
            (
                OpRecord::Run {
                    program: "p".into(),
                    args: Vec::new(),
                    line: "p".into(),
                    cwd: "c".into(),
                    background: false,
                    pid: None,
                    log: None,
                    detached: false,
                    end: None,
                    class: None,
                },
                "a command cannot be undone",
            ),
        ] {
            let row = Row {
                id: 1,
                task: "t".into(),
                step: 1,
                call_id: "c".into(),
                tool: "x".into(),
                status: StepStatus::Done,
                summary: "s".into(),
                record,
                progress: None,
                note: None,
                allowed_by: None,
                chat: None,
                created_at: 0,
                updated_at: 0,
            };
            let why = inner.undo_row(&row).unwrap_err().1;
            assert_eq!(why, words);
        }
    }
}
