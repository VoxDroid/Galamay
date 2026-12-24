//! Recovery on start (section 8): settle every step that was interrupted,
//! by looking at the disk, and report what was found.

use std::fs;
use std::path::{Path, PathBuf};

use crate::db::{OpRecord, Progress, Row};
use crate::durable::{
    clear_half_put_back, is_placeholder, place_dir_no_clobber, place_file_no_clobber,
    remove_file_forced, remove_placeholder, remove_same, remove_temp, same_at,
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

/// Removes `p` if it is an empty folder: what Galamay leaves at a folder's new
/// name when it stops while placing it there (see
/// [`crate::durable::place_dir_no_clobber`]).
fn remove_reserved_folder(p: &Path) {
    if is_empty_dir(p) {
        let _ = fs::remove_dir(p);
    }
}

/// Where an interrupted relocation stands.
enum Reloc {
    /// The item is at the target (any leftovers are described).
    Completed(Option<String>),
    /// The item is still at the source; the path names where a copy may be.
    NotDone(Option<String>),
    /// Only what was left at the source is there.
    CopyGone,
    /// The whole one is at neither place; the path names where a copy may be.
    Lost(Option<String>),
}

/// Content listing of a tree: relative path, and SHA-256 for files.
fn content_listing(root: &Path) -> std::io::Result<Vec<(String, String)>> {
    let mut out = Vec::new();
    let mut stack: Vec<(PathBuf, String)> = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, rel)) = stack.pop() {
        for entry in crate::durable::entries(&dir)? {
            let entry = entry?;
            let name = crate::hash::exact_text(&entry.file_name());
            let r = if rel.is_empty() {
                name
            } else {
                format!("{rel}/{name}")
            };
            let m = crate::fault::at("recovery.stat", &entry.path())
                .and_then(|()| fs::symlink_metadata(entry.path()))?;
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

/// Whether what is at both places may be the same: also when a part of it
/// cannot be read now.
fn may_be_same(a: &Path, b: &Path, is_dir: bool) -> bool {
    if is_dir {
        !matches!((content_listing(a), content_listing(b)), (Ok(x), Ok(y)) if x != y)
    } else {
        !matches!((hash_file(a), hash_file(b)), (Ok(x), Ok(y)) if x != y)
    }
}

/// The copy a relocation had finished is gone, and with it what had already
/// been removed from the source.
const COPY_GONE: &str = "Interrupted while the item was removed from its old place. Its copy is not at the other place now, so what is left at the old place was kept.";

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
/// Both must be the very ones Galamay worked on, `ids`: what the user copied
/// there, or another drive with the same name, is never touched.
/// Returns what stays at the source, in words.
fn finish_source(src: &Path, dst: &Path, ids: [&Option<String>; 2]) -> Option<String> {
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
    // Equal ones come from a file system without file ids: they prove nothing.
    if ids[0] == ids[1] || !(is_the_one(src, ids[0]) && is_the_one(dst, ids[1])) {
        return Some(format!(
            "{} was left at the old place, too: it may not be what Galamay was moving.",
            shown(src)
        ));
    }
    // The crash may have come while what had been removed was being put back.
    clear_half_put_back(src, dst);
    let kept = remove_same(src, dst).unwrap_or_else(|_| vec![src.to_path_buf()]);
    (!kept.is_empty()).then(|| left_there(src, dst, &kept))
}

fn is_the_one(p: &Path, id: &Option<String>) -> bool {
    id.is_some() && crate::paths::identity(p).ok() == *id
}

/// Whether something may be at `p` that cannot be seen now, as on a drive
/// that is not connected: its folder is not there either.
fn is_away(p: &Path) -> bool {
    use std::io::ErrorKind::{NotADirectory, NotFound};
    match fs::symlink_metadata(p) {
        Ok(_) => false,
        Err(e) if !matches!(e.kind(), NotFound | NotADirectory) => true,
        Err(_) => p.parent().is_none_or(|d| fs::metadata(d).is_err()),
    }
}

/// Settles an interrupted relocation. It is always settled at once, also when
/// a drive is not there: what has happened is known from how far it got.
fn reloc_recover(src: &Path, dst: &Path, is_dir: bool, progress: Option<&Progress>) -> Reloc {
    let drop_reservation = || {
        if is_dir {
            remove_reserved_folder(dst);
        } else {
            remove_placeholder(dst);
        }
    };
    match progress {
        // Nothing was removed from the source, or it was put back, so it is
        // whole. A copy is only named: it cannot be told from the user's own.
        Some(Progress::Copying { temp, back }) => {
            let temp = Path::new(temp);
            if !back {
                remove_temp(temp);
                drop_reservation();
            }
            let copy = if *back { dst } else { temp };
            let left = if exists(dst) && (*back || !exists(src) || may_be_same(src, dst, is_dir)) {
                Some(crate::paths::display(dst))
            } else {
                (exists(copy) || is_away(copy)).then(|| crate::paths::display(copy))
            };
            match (exists(src) || is_away(src), exists(dst)) {
                (true, _) => Reloc::NotDone(left),
                (false, true) if !back => Reloc::Completed(None),
                (false, _) => Reloc::Lost(left),
            }
        }
        Some(Progress::Copied { src: a, dst: b }) => {
            // A link at the target is not the copy.
            let copy = fs::symlink_metadata(dst).is_ok_and(|m| !m.is_symlink());
            // A single file is whole until it is gone.
            let whole = !is_dir && exists(src) && (a.is_none() || is_the_one(src, a));
            match (exists(src), copy) {
                (true, true) => Reloc::Completed(finish_source(src, dst, [a, b])),
                (_, false) if whole => {
                    Reloc::NotDone(is_away(dst).then(|| crate::paths::display(dst)))
                }
                (_, false) if is_away(dst) => Reloc::Completed(Some(away(dst))),
                (false, _) if is_away(src) => Reloc::Completed(Some(away(src))),
                (false, true) => Reloc::Completed(None),
                (true, false) => Reloc::CopyGone,
                (false, false) => Reloc::Lost(None),
            }
        }
        // A rename: atomic, so the item is in one place. A reservation left
        // at the target (an empty file or folder) is removed.
        _ => match (exists(src), exists(dst)) {
            (false, true) => Reloc::Completed(None),
            (true, false) => Reloc::NotDone(None),
            (true, true) => {
                drop_reservation();
                Reloc::NotDone(None)
            }
            (false, false) => Reloc::Lost(None),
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
        // Its fingerprint is known, so it can be undone if the copy turns up
        // again, as with a drive that was not there.
        let was_copied = matches!(row.progress, Some(Progress::Copied { .. }))
            && matches!(
                &row.record,
                OpRecord::Move { fingerprint, .. } | OpRecord::Delete { fingerprint, .. }
                    if fingerprint.is_some()
            );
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
                    // Before the temporary folder, so that a stop here is
                    // settled at the next start too.
                    remove_reserved_folder(Path::new(path));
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
                        Reloc::Lost(None)
                    }
                } else {
                    reloc_recover(f, t, *is_dir, row.progress.as_ref())
                };
                match outcome {
                    Reloc::Completed(extra) => {
                        let rec = rec.fingerprinted(|| fingerprint(t, *is_dir).ok());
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
                    Reloc::CopyGone => done(rec, COPY_GONE),
                    Reloc::Lost(_) if was_copied => done(rec, LOST),
                    Reloc::Lost(p) => failed(rec, &with_extra(LOST, p.map(|p| part_left(&p)))),
                }
            }
            OpRecord::Delete {
                path,
                trash,
                is_dir,
                ..
            } => {
                let (p, t) = (Path::new(path), Path::new(trash));
                match reloc_recover(p, t, *is_dir, row.progress.as_ref()) {
                    Reloc::Completed(extra) => {
                        let rec = rec.fingerprinted(|| fingerprint(t, *is_dir).ok());
                        let note = with_extra(
                            "Interrupted after the item went to Galamay's trash; the step counts as done.",
                            extra,
                        );
                        (StepStatus::Done, rec, note)
                    }
                    Reloc::CopyGone => done(rec, COPY_GONE),
                    Reloc::Lost(_) if was_copied => done(rec, LOST),
                    Reloc::NotDone(extra) => {
                        // Its folder of its own in the trash is empty.
                        let _ = t.parent().map(fs::remove_dir);
                        failed(
                            rec,
                            &with_extra(
                                "Interrupted before the item was moved to the trash. It is still at its place.",
                                extra.map(|p| part_left(&p)),
                            ),
                        )
                    }
                    Reloc::Lost(p) => failed(rec, &with_extra(LOST, p.map(|p| part_left(&p)))),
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
        const CHANGED: &str =
            "Undo was interrupted, and the file has changed since, so it was kept as it is.";
        // The file, which is not as it was before the step.
        let kept = |p: &Path, hash: &str| done(if hash_is(p, hash) { KEPT } else { CHANGED });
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
                    // Left by a stop while the folder was put back.
                    if !*removing {
                        remove_reserved_folder(Path::new(path));
                    }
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
                        // The empty file that held the name, left by a stop
                        // while the file was put back.
                        remove_placeholder(p);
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
                            kept(p, hash)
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
                        // An empty old content looks like the empty file that
                        // holds the name while a changed version is put back.
                        let half_back =
                            is_placeholder(p) && hash_file(&a).is_ok_and(|h| h != *new_hash);
                        if old_ok && !half_back {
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
                            kept(p, new_hash)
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
                    reloc_recover(t, f, *is_dir, row.progress.as_ref())
                };
                match outcome {
                    Reloc::Completed(extra) => {
                        (StepStatus::Undone, rec.clone(), with_extra(FINISHED, extra))
                    }
                    Reloc::NotDone(None) => done(KEPT),
                    Reloc::NotDone(Some(p)) => done(&format!(
                        "Undo was interrupted and taken back, but a copy, or a part of one, may still be at the original place: {p}. Move it away, then the step can be undone again."
                    )),
                    Reloc::CopyGone => done(COPY_GONE),
                    Reloc::Lost(_) => done(LOST),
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
                        let _ = t.parent().map(fs::remove_dir);
                        (StepStatus::Undone, rec.clone(), with_extra(FINISHED, extra))
                    }
                    Reloc::NotDone(None) => done(KEPT),
                    Reloc::NotDone(Some(p)) => done(&format!(
                        "Undo was interrupted and taken back, but a copy, or a part of one, may still be at the original place: {p}. Move it away, then the step can be undone again."
                    )),
                    Reloc::CopyGone => done(COPY_GONE),
                    Reloc::Lost(_) => done(LOST),
                }
            }
        }
    }
}

fn part_left(p: &str) -> String {
    format!("A copy, or a part of one, may still be at the new place: {p}.")
}

fn away(p: &Path) -> String {
    format!(
        "{} cannot be reached now, so what is still at the old place was left there.",
        crate::paths::display(p)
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

#[cfg(test)]
mod refusal_tests {
    use super::*;
    use std::io::ErrorKind::PermissionDenied;

    fn folder(d: &Path, name: &str) -> PathBuf {
        let p = d.join(name);
        fs::create_dir(&p).unwrap();
        fs::write(p.join("f"), name).unwrap();
        p
    }

    /// Two trees that cannot be compared may be one and the same, so nothing
    /// is said to be a copy of the user's own.
    #[test]
    fn a_tree_that_cannot_be_listed_is_not_told_apart() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (folder(d.path(), "a"), folder(d.path(), "b"));
        assert!(!may_be_same(&a, &b, true));
        for point in ["durable.entry", "recovery.stat"] {
            let _no = crate::fault::arm(point, d.path(), 0, PermissionDenied);
            assert!(content_listing(&a).is_err(), "{point}");
            assert!(may_be_same(&a, &b, true), "{point}");
        }
    }

    #[test]
    fn a_half_made_copy_that_cannot_be_removed_is_named() {
        let d = tempfile::tempdir().unwrap();
        let (src, temp) = (folder(d.path(), "src"), folder(d.path(), "temp"));
        let dst = d.path().join("dst");
        let _held = crate::fault::arm("durable.entry", &temp, 0, PermissionDenied);
        let progress = Progress::Copying {
            temp: temp.to_string_lossy().into_owned(),
            back: false,
        };
        let Reloc::NotDone(left) = reloc_recover(&src, &dst, true, Some(&progress)) else {
            panic!("the source is whole");
        };
        assert_eq!(left, Some(crate::paths::display(&temp)));
        assert!(src.join("f").exists() && temp.join("f").exists());
    }
}
