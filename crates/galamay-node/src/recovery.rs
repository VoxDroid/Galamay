//! Recovery on start (section 8): settle every step that was interrupted,
//! by looking at the disk, and report what was found.

use std::fs;
use std::path::{Path, PathBuf};

use crate::db::{OpRecord, Progress, Row};
use crate::durable::{
    is_placeholder, place_dir_no_clobber, place_file_no_clobber, remove_file_forced,
    remove_placeholder, remove_same, remove_temp, same_at,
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
    /// The item is still at the source; the path names what is left of a copy.
    NotDone(Option<String>),
    /// This place cannot be reached now, so nothing is known: a later start
    /// looks again.
    Unreachable(String),
    /// Only what was left at the source is there.
    CopyGone,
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

/// The copy a relocation had finished is gone, and with it what had already
/// been removed from the source.
const COPY_GONE: &str = "Interrupted while the item was removed from its old place. Its copy at the other place is gone, so only what is left at the old place could be kept.";

/// Says what of `src` was left there though its copy at `dst` stands: `kept`
/// as [`remove_same`] returns it, what is in a folder before the folder.
pub(crate) fn left_there(src: &Path, dst: &Path, kept: &[PathBuf]) -> String {
    let first = kept.first().map_or(src, PathBuf::as_path);
    let others = kept.iter().any(|p| !first.starts_with(p));
    let rel = first.strip_prefix(src).unwrap_or(first);
    let same = fs::symlink_metadata(first).is_ok_and(|m| same_at(dst, rel, first, &m));
    let why = if same || (first.is_file() && fs::File::open(first).is_err()) {
        "it could not be read or removed"
    } else {
        "it is not the same at the new one"
    };
    let first = crate::paths::display(first);
    if others {
        format!("{first} and others were left at the old place, too: {why}.")
    } else {
        format!("{first} was left at the old place, too: {why}.")
    }
}

/// Finishes a relocation after a complete, verified copy: removes what is
/// left of the source, each thing only if the same is at the copy. Anything
/// may have been written, replaced or linked at either place since, so
/// nothing is ever copied back and nothing removed from the copy (section 8).
/// Returns what stays at the source, in words.
fn finish_source(src: &Path, dst: &Path) -> Option<String> {
    let shown = crate::paths::display;
    // Through a link both places may be one, and each file its own copy.
    for p in [src, dst] {
        if let Err(why) = crate::undo::location(p) {
            return Some(format!(
                "{} was left at the old place, too, because of {}: {why}.",
                shown(src),
                shown(p)
            ));
        }
    }
    let id = |p: &Path| crate::paths::identity(p).ok();
    if id(src).is_none_or(|a| id(dst) == Some(a)) {
        return Some(format!(
            "{} was left where it is: both places are the same.",
            shown(src)
        ));
    }
    let kept = remove_same(src, dst).unwrap_or_else(|_| vec![src.to_path_buf()]);
    (!kept.is_empty()).then(|| left_there(src, dst, &kept))
}

/// Whether something may be at `p` that cannot be seen now, as on a drive
/// that is not connected: its folder is not there either. Galamay's own
/// trash is always there.
fn is_away(p: &Path, trash: &Path) -> bool {
    match fs::symlink_metadata(p) {
        Ok(_) => false,
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => true,
        Err(_) => !p.starts_with(trash) && p.parent().is_none_or(|d| fs::metadata(d).is_err()),
    }
}

fn reloc_recover(
    src: &Path,
    dst: &Path,
    is_dir: bool,
    progress: Option<&Progress>,
    trash: &Path,
) -> Reloc {
    if matches!(progress, Some(Progress::Copying { .. } | Progress::Copied))
        && let Some(p) = [src, dst].into_iter().find(|p| is_away(p, trash))
    {
        return Reloc::Unreachable(crate::paths::display(p));
    }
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
        Some(Progress::Copying { back: true, .. }) => match (exists(src), exists(dst)) {
            (true, false) => Reloc::NotDone(None),
            (true, true) => {
                Reloc::NotDone(finish_source(dst, src).map(|_| crate::paths::display(dst)))
            }
            // The whole one is gone, and the copy was being removed.
            (false, _) => Reloc::Lost,
        },
        Some(Progress::Copying { temp, .. }) => {
            remove_temp(Path::new(temp));
            match (exists(src), exists(dst)) {
                (true, true) => {
                    if identical(src, dst, is_dir)
                        && !(is_dir && is_empty_dir(dst) && !is_empty_dir(src))
                    {
                        Reloc::Completed(finish_source(src, dst))
                    } else {
                        drop_reservation();
                        Reloc::NotDone(None)
                    }
                }
                (false, true) => Reloc::Completed(None),
                (true, false) => Reloc::NotDone(None),
                (false, false) => Reloc::Lost,
            }
        }
        Some(Progress::Copied) => match (exists(src), exists(dst)) {
            // A link at the target is not the copy.
            (true, true) if !fs::symlink_metadata(dst).is_ok_and(|m| m.is_symlink()) => {
                Reloc::Completed(finish_source(src, dst))
            }
            (false, true) => Reloc::Completed(None),
            (true, _) if is_dir => Reloc::CopyGone,
            (true, _) => Reloc::NotDone(None),
            (false, false) => Reloc::Lost,
        },
        // A rename: atomic, so the item is in one place. A reservation left
        // at the target (an empty file or folder) is removed.
        _ => match (exists(src), exists(dst)) {
            (false, true) => Reloc::Completed(None),
            (true, false) => Reloc::NotDone(None),
            (true, true) => {
                drop_reservation();
                Reloc::NotDone(None)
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
            // A step that stays open keeps its progress for the next start.
            let progress = row.progress.as_ref().filter(|_| status == row.status);
            self.db
                .update(row.id, status, &rec, progress, Some(&note))?;
            report.steps.push(entry(&row, status, note));
        }
        for row in self.db.rows_with_status(StepStatus::Undoing)? {
            let (status, rec, note) = self.recover_undoing(&row);
            // A step that stays open keeps its progress for the next start.
            let progress = row.progress.as_ref().filter(|_| status == row.status);
            self.db
                .update(row.id, status, &rec, progress, Some(&note))?;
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
                        Reloc::NotDone(None)
                    } else {
                        Reloc::Lost
                    }
                } else {
                    reloc_recover(f, t, *is_dir, row.progress.as_ref(), &self.trash)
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
                    Reloc::NotDone(extra) => failed(
                        rec,
                        &with_extra(
                            "Interrupted before the move. Everything is still at the original place.",
                            extra.map(|p| part_left(&p)),
                        ),
                    ),
                    Reloc::CopyGone => failed(rec, COPY_GONE),
                    Reloc::Unreachable(p) => (row.status, rec, away(&p)),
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
                match reloc_recover(p, t, *is_dir, row.progress.as_ref(), &self.trash) {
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
                    Reloc::CopyGone => failed(rec, COPY_GONE),
                    Reloc::Unreachable(p) => (row.status, rec, away(&p)),
                    Reloc::NotDone(extra) => {
                        if let Some(bin) = t.parent() {
                            let _ = fs::remove_dir(bin);
                        }
                        failed(
                            rec,
                            &with_extra(
                                "Interrupted before the item was moved to the trash. It is still at its place.",
                                extra.map(|p| part_left(&p)),
                            ),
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
            OpRecord::Extract {
                path, fingerprint, ..
            } => match &row.progress {
                Some(Progress::Aside {
                    aside, removing, ..
                }) if exists(Path::new(aside)) => {
                    let a = Path::new(aside);
                    let same = fingerprint.is_some()
                        && crate::hash::fingerprint(a, true).ok() == *fingerprint;
                    if *removing || same {
                        let _ = crate::durable::remove_tree(a);
                        undone(FINISHED)
                    } else if place_dir_no_clobber(a, Path::new(path)).is_ok() {
                        done(
                            "Undo was interrupted; the folder no longer holds just what Galamay extracted, so it was kept.",
                        )
                    } else {
                        done(
                            "Undo was interrupted; the folder was set aside and could not be put back. Look for a folder starting with .galamay-tmp- next to it.",
                        )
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
                    Some(Progress::Aside { aside, temp, .. }) => {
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
                        Reloc::NotDone(None)
                    }
                } else {
                    reloc_recover(t, f, *is_dir, row.progress.as_ref(), &self.trash)
                };
                match outcome {
                    Reloc::Completed(extra) => {
                        (StepStatus::Undone, rec.clone(), with_extra(FINISHED, extra))
                    }
                    Reloc::NotDone(None) => done(KEPT),
                    Reloc::NotDone(Some(p)) => done(&format!(
                        "Undo was interrupted and taken back, but a part of what it had put back was left: {p}. Move that away, then the step can be undone again."
                    )),
                    Reloc::CopyGone => done(COPY_GONE),
                    Reloc::Unreachable(p) => (row.status, rec.clone(), away(&p)),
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
                match reloc_recover(t, p, *is_dir, row.progress.as_ref(), &self.trash) {
                    Reloc::Completed(extra) => {
                        if let Some(bin) = t.parent() {
                            let _ = fs::remove_dir(bin);
                        }
                        (StepStatus::Undone, rec.clone(), with_extra(FINISHED, extra))
                    }
                    Reloc::NotDone(None) => done(KEPT),
                    Reloc::NotDone(Some(p)) => done(&format!(
                        "Undo was interrupted and taken back, but a part of what it had put back was left: {p}. Move that away, then the step can be undone again."
                    )),
                    Reloc::CopyGone => done(COPY_GONE),
                    Reloc::Unreachable(p) => (row.status, rec.clone(), away(&p)),
                    Reloc::Lost => done(LOST),
                }
            }
        }
    }
}

fn part_left(p: &str) -> String {
    format!("Part of the copy was left at the new place, too: {p}.")
}

fn away(p: &str) -> String {
    format!(
        "{p} cannot be reached now, so this step stays open. Galamay looks at it again at its next start."
    )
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
