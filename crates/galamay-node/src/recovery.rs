//! Recovery on start (section 8): settle every step that was interrupted,
//! by looking at the disk, and report what was found.

use std::fs;
use std::path::{Path, PathBuf};

use crate::db::{OpRecord, Progress, Row};
use crate::durable::{
    is_placeholder, place_file_no_clobber, remove_file_forced, remove_placeholder, remove_temp,
    remove_tree_checked, restore_from_copy,
};
use crate::error::NodeError;
use crate::hash::{fingerprint, hash_file};
use crate::node::Inner;
use crate::types::{RecoveredStep, RecoveryReport, StepStatus};

fn exists(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok()
}

fn hash_is(p: &Path, h: &str) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.is_file()) && hash_file(p).is_ok_and(|x| x == h)
}

fn is_empty_dir(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())
        && fs::read_dir(p).is_ok_and(|mut r| r.next().is_none())
}

/// Where an interrupted relocation stands.
enum Reloc {
    /// The item is at the target (any leftovers are described).
    Completed(Option<String>),
    /// The item is still at the source.
    NotDone,
    /// Neither place has it.
    Lost,
}

/// Content listing of a tree: relative path, and SHA-256 for files.
fn content_listing(root: &Path) -> std::io::Result<Vec<(String, String)>> {
    let mut out = Vec::new();
    let mut stack: Vec<(PathBuf, String)> = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, rel)) = stack.pop() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let name = crate::hash::exact_text(&entry.file_name());
            let r = if rel.is_empty() {
                name
            } else {
                format!("{rel}/{name}")
            };
            let m = fs::symlink_metadata(entry.path())?;
            if m.is_dir() {
                out.push((r.clone(), "dir".into()));
                stack.push((entry.path(), r));
            } else {
                out.push((r, hash_file(&entry.path())?));
            }
        }
    }
    out.sort();
    Ok(out)
}

fn identical(a: &Path, b: &Path, is_dir: bool) -> bool {
    if is_dir {
        matches!((content_listing(a), content_listing(b)), (Ok(x), Ok(y)) if x == y)
    } else {
        matches!((hash_file(a), hash_file(b)), (Ok(x), Ok(y)) if x == y)
    }
}

/// Finishes a relocation after a complete, verified copy: removes what is
/// left of the source, each file only if it is identical to its copy. If
/// something differs or cannot be removed, the move is taken back instead:
/// what was removed is copied back and the copy is removed, so the item is
/// whole at its old place (section 8).
fn finish_source(src: &Path, dst: &Path, is_dir: bool) -> Reloc {
    if !exists(src) {
        return Reloc::Completed(None);
    }
    let kept = if is_dir {
        remove_tree_checked(src, Some(dst)).unwrap_or_else(|_| vec![src.to_path_buf()])
    } else if identical(src, dst, false) && remove_file_forced(src).is_ok() {
        Vec::new()
    } else {
        vec![src.to_path_buf()]
    };
    if kept.is_empty() {
        return Reloc::Completed(None);
    }
    match restore_from_copy(src, dst, is_dir) {
        Ok(()) => Reloc::NotDone,
        Err(e) => Reloc::Completed(Some(format!(
            "{} could not be removed from the old place and putting the rest back failed ({}); the item is partly at both places.",
            crate::paths::display(&kept[0]),
            crate::text::io_text(&e)
        ))),
    }
}

fn reloc_recover(src: &Path, dst: &Path, is_dir: bool, progress: Option<&Progress>) -> Reloc {
    let drop_reservation = || {
        if is_dir {
            if is_empty_dir(dst) {
                let _ = fs::remove_dir(dst);
            }
        } else {
            remove_placeholder(dst);
        }
    };
    match progress {
        Some(Progress::Copying { temp }) => {
            remove_temp(Path::new(temp));
            match (exists(src), exists(dst)) {
                (true, true) => {
                    if identical(src, dst, is_dir)
                        && !(is_dir && is_empty_dir(dst) && !is_empty_dir(src))
                    {
                        finish_source(src, dst, is_dir)
                    } else {
                        drop_reservation();
                        Reloc::NotDone
                    }
                }
                (false, true) => Reloc::Completed(None),
                (true, false) => Reloc::NotDone,
                (false, false) => Reloc::Lost,
            }
        }
        Some(Progress::Copied) => match (exists(src), exists(dst)) {
            (_, true) => finish_source(src, dst, is_dir),
            (true, false) => Reloc::NotDone,
            (false, false) => Reloc::Lost,
        },
        // A rename: atomic, so the item is in one place. A reservation left
        // at the target (an empty file or folder) is removed.
        _ => match (exists(src), exists(dst)) {
            (false, true) => Reloc::Completed(None),
            (true, false) => Reloc::NotDone,
            (true, true) => {
                drop_reservation();
                Reloc::NotDone
            }
            (false, false) => Reloc::Lost,
        },
    }
}

fn on_disk_name_is(p: &Path) -> bool {
    match (fs::canonicalize(p), p.file_name()) {
        (Ok(real), Some(want)) => real.file_name() == Some(want),
        _ => false,
    }
}

const LOST: &str =
    "The item could not be found at either place. Check the folders and Galamay's trash.";

impl Inner {
    pub(crate) fn recover(&mut self) -> Result<RecoveryReport, NodeError> {
        let mut report = RecoveryReport::default();
        for row in self.db.rows_with_status(StepStatus::Pending)? {
            let (status, rec, note) = self.recover_pending(&row);
            self.db.update(row.id, status, &rec, None, Some(&note))?;
            report.steps.push(entry(&row, status, note));
        }
        for row in self.db.rows_with_status(StepStatus::Undoing)? {
            let (status, rec, note) = self.recover_undoing(&row);
            self.db.update(row.id, status, &rec, None, Some(&note))?;
            report.steps.push(entry(&row, status, note));
        }
        Ok(report)
    }

    fn recover_pending(&self, row: &Row) -> (StepStatus, OpRecord, String) {
        let rec = row.record.clone();
        let done = |rec: OpRecord, note: &str| (StepStatus::Done, rec, note.to_string());
        let failed = |rec: OpRecord, note: &str| (StepStatus::Failed, rec, note.to_string());
        match &row.record {
            OpRecord::Run { .. } => failed(
                rec,
                "Galamay stopped before this command started, so it did not run.",
            ),
            OpRecord::External { tool, .. } if tool == "chat.ask" => failed(
                rec,
                "Galamay stopped before the question was sent or confirmed, so whether it went is not known.",
            ),
            OpRecord::External { .. } => failed(
                rec,
                "Galamay stopped before the server answered, so whether the call ran is not known.",
            ),
            OpRecord::Extract {
                path,
                temp,
                fingerprint,
            } => {
                let t = Path::new(temp);
                if exists(t) {
                    let _ = crate::durable::remove_tree(t);
                    failed(
                        rec,
                        "Interrupted before the archive was extracted. Nothing was left behind.",
                    )
                } else if fingerprint.is_some() && exists(Path::new(path)) {
                    done(
                        rec,
                        "Interrupted after the archive was extracted; the step counts as done.",
                    )
                } else {
                    failed(
                        rec,
                        "Interrupted before the archive was extracted. Nothing was left behind.",
                    )
                }
            }
            OpRecord::Note { .. } => done(rec, "Galamay stopped while it recorded this note."),
            OpRecord::GitCommit { .. } => failed(
                rec,
                "Galamay stopped while git was committing, so whether the commit was made is not known; git.log shows it.",
            ),
            OpRecord::GitWorktree { .. } => failed(
                rec,
                "Galamay stopped while git was making or removing a worktree, so how far it got is not known; git worktree list in the repository shows it.",
            ),
            OpRecord::Mkdir { path, created } => {
                let present: Vec<String> = created
                    .iter()
                    .filter(|d| fs::symlink_metadata(d).is_ok_and(|m| m.is_dir()))
                    .cloned()
                    .collect();
                if present.is_empty() {
                    failed(
                        rec,
                        "Interrupted before any folder was created. Nothing was changed.",
                    )
                } else {
                    done(
                        OpRecord::Mkdir {
                            path: path.clone(),
                            created: present,
                        },
                        "Interrupted, but the folders had been created; the step counts as done.",
                    )
                }
            }
            OpRecord::WriteNew {
                path, hash, temp, ..
            } => {
                let (p, t) = (Path::new(path), Path::new(temp));
                if hash_is(p, hash) {
                    remove_temp(t);
                    done(
                        rec,
                        "Interrupted after the file was written; the step counts as done.",
                    )
                } else {
                    if exists(t) {
                        remove_placeholder(p);
                    }
                    remove_temp(t);
                    failed(
                        rec,
                        "Interrupted before the file was written. Nothing was left behind.",
                    )
                }
            }
            OpRecord::Overwrite {
                path,
                new_hash,
                temp,
                ..
            } => {
                remove_temp(Path::new(temp));
                if hash_is(Path::new(path), new_hash) {
                    done(
                        rec,
                        "Interrupted after the file was replaced; the step counts as done.",
                    )
                } else {
                    failed(
                        rec,
                        "Interrupted before the file was replaced. The old content is still in place.",
                    )
                }
            }
            OpRecord::Copy { to, temp, hash, .. } => {
                let (p, t) = (Path::new(to), Path::new(temp));
                if hash.as_deref().is_some_and(|h| hash_is(p, h)) {
                    remove_temp(t);
                    done(
                        rec,
                        "Interrupted after the copy was made; the step counts as done.",
                    )
                } else {
                    if exists(t) && hash.is_some() {
                        remove_placeholder(p);
                    }
                    remove_temp(t);
                    failed(
                        rec,
                        "Interrupted before the copy was finished. The partial copy was removed.",
                    )
                }
            }
            OpRecord::Move {
                from,
                to,
                is_dir,
                case_rename,
                ..
            } => {
                let (f, t) = (Path::new(from), Path::new(to));
                let outcome = if *case_rename {
                    if on_disk_name_is(t) {
                        Reloc::Completed(None)
                    } else if exists(f) {
                        Reloc::NotDone
                    } else {
                        Reloc::Lost
                    }
                } else {
                    reloc_recover(f, t, *is_dir, row.progress.as_ref())
                };
                match outcome {
                    Reloc::Completed(extra) => {
                        let rec = OpRecord::Move {
                            from: from.clone(),
                            to: to.clone(),
                            is_dir: *is_dir,
                            case_rename: *case_rename,
                            fingerprint: fingerprint(t, *is_dir).ok(),
                        };
                        let note = with_extra(
                            "Interrupted after the move; the move was completed and counts as done.",
                            extra,
                        );
                        (StepStatus::Done, rec, note)
                    }
                    Reloc::NotDone => failed(
                        rec,
                        "Interrupted before the move. Everything is still at the original place.",
                    ),
                    Reloc::Lost => failed(rec, LOST),
                }
            }
            OpRecord::Delete {
                path,
                trash,
                is_dir,
                part_of,
                ..
            } => {
                let (p, t) = (Path::new(path), Path::new(trash));
                match reloc_recover(p, t, *is_dir, row.progress.as_ref()) {
                    Reloc::Completed(extra) => {
                        let rec = OpRecord::Delete {
                            path: path.clone(),
                            trash: trash.clone(),
                            is_dir: *is_dir,
                            fingerprint: fingerprint(t, *is_dir).ok(),
                            part_of: *part_of,
                        };
                        let note = with_extra(
                            "Interrupted after the item went to Galamay's trash; the step counts as done.",
                            extra,
                        );
                        (StepStatus::Done, rec, note)
                    }
                    Reloc::NotDone => {
                        if let Some(bin) = t.parent() {
                            let _ = fs::remove_dir(bin);
                        }
                        failed(
                            rec,
                            "Interrupted before the item was moved to the trash. It is still at its place.",
                        )
                    }
                    Reloc::Lost => failed(rec, LOST),
                }
            }
        }
    }

    fn recover_undoing(&self, row: &Row) -> (StepStatus, OpRecord, String) {
        let rec = row.record.clone();
        let done = |note: &str| (StepStatus::Done, rec.clone(), note.to_string());
        let undone = |note: &str| (StepStatus::Undone, rec.clone(), note.to_string());
        const KEPT: &str =
            "Undo was interrupted before it changed anything; the step can be undone again.";
        const FINISHED: &str =
            "Undo was interrupted after it had reversed this step; it counts as undone.";
        match &row.record {
            OpRecord::Run { .. } => done("A command is never undone."),
            OpRecord::External { .. } => done("A server call is never undone."),
            OpRecord::GitCommit { .. } => done("A commit is never undone by Galamay."),
            OpRecord::GitWorktree { .. } => done("A git worktree is never undone by Galamay."),
            OpRecord::Note { .. } => done("A note is never undone."),
            OpRecord::Extract { path, .. } => match &row.progress {
                Some(Progress::Aside { aside, .. }) if exists(Path::new(aside)) => {
                    if exists(Path::new(path)) {
                        done(KEPT)
                    } else {
                        let _ = crate::durable::remove_tree(Path::new(aside));
                        undone(FINISHED)
                    }
                }
                _ if exists(Path::new(path)) => done(KEPT),
                _ => undone(FINISHED),
            },
            OpRecord::Mkdir { created, .. } => {
                if created.iter().any(|d| exists(Path::new(d))) {
                    done(
                        "Undo was interrupted; some folders remain, and the step can be undone again.",
                    )
                } else {
                    undone(FINISHED)
                }
            }
            OpRecord::WriteNew { path, hash, .. }
            | OpRecord::Copy {
                to: path,
                hash: Some(hash),
                ..
            } => {
                let p = Path::new(path);
                match &row.progress {
                    Some(Progress::Aside { aside, .. }) if exists(Path::new(aside)) => {
                        let a = Path::new(aside);
                        if hash_is(a, hash) {
                            let _ = remove_file_forced(a);
                            undone(FINISHED)
                        } else if place_file_no_clobber(a, p).is_ok() {
                            done(KEPT)
                        } else {
                            done(
                                "Undo was interrupted; the file was set aside and could not be put back. Look for a file starting with .galamay-tmp- next to it.",
                            )
                        }
                    }
                    _ => {
                        if exists(p) {
                            done(KEPT)
                        } else {
                            undone(FINISHED)
                        }
                    }
                }
            }
            OpRecord::Copy { .. } => done(KEPT),
            OpRecord::Overwrite {
                path,
                old_blob,
                new_hash,
                ..
            } => {
                let p = Path::new(path);
                let (aside, temp) = match &row.progress {
                    Some(Progress::Aside { aside, temp }) => {
                        (Some(PathBuf::from(aside)), temp.as_ref().map(PathBuf::from))
                    }
                    _ => (None, None),
                };
                if let Some(t) = &temp {
                    remove_temp(t);
                }
                let old_ok = hash_is(p, old_blob);
                match aside.filter(|a| exists(a)) {
                    Some(a) => {
                        if old_ok {
                            if hash_is(&a, new_hash) {
                                let _ = remove_file_forced(&a);
                            }
                            undone(FINISHED)
                        } else {
                            if is_placeholder(p) {
                                remove_placeholder(p);
                            }
                            if place_file_no_clobber(&a, p).is_ok() {
                                done(KEPT)
                            } else {
                                done(
                                    "Undo was interrupted; Galamay's version was set aside and could not be put back. Look for a file starting with .galamay-tmp- next to it.",
                                )
                            }
                        }
                    }
                    None => {
                        if old_ok {
                            undone(FINISHED)
                        } else {
                            done(KEPT)
                        }
                    }
                }
            }
            OpRecord::Move {
                from,
                to,
                is_dir,
                case_rename,
                ..
            } => {
                let (f, t) = (Path::new(from), Path::new(to));
                let outcome = if *case_rename {
                    if on_disk_name_is(f) {
                        Reloc::Completed(None)
                    } else {
                        Reloc::NotDone
                    }
                } else {
                    reloc_recover(t, f, *is_dir, row.progress.as_ref())
                };
                match outcome {
                    Reloc::Completed(extra) => {
                        (StepStatus::Undone, rec.clone(), with_extra(FINISHED, extra))
                    }
                    Reloc::NotDone => done(KEPT),
                    Reloc::Lost => done(LOST),
                }
            }
            OpRecord::Delete {
                path,
                trash,
                is_dir,
                ..
            } => {
                let (p, t) = (Path::new(path), Path::new(trash));
                match reloc_recover(t, p, *is_dir, row.progress.as_ref()) {
                    Reloc::Completed(extra) => {
                        if let Some(bin) = t.parent() {
                            let _ = fs::remove_dir(bin);
                        }
                        (StepStatus::Undone, rec.clone(), with_extra(FINISHED, extra))
                    }
                    Reloc::NotDone => done(KEPT),
                    Reloc::Lost => done(LOST),
                }
            }
        }
    }
}

fn with_extra(base: &str, extra: Option<String>) -> String {
    match extra {
        Some(e) => format!("{base} {e}"),
        None => base.to_string(),
    }
}

fn entry(row: &Row, status: StepStatus, note: String) -> RecoveredStep {
    RecoveredStep {
        task: row.task.clone(),
        step: row.step,
        tool: row.tool.clone(),
        summary: row.summary.clone(),
        status,
        note,
    }
}
