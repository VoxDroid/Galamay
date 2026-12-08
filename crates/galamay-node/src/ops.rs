//! Running the tools, with the write-ahead journal (section 8).

use std::collections::BinaryHeap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use crate::db::{OpRecord, Progress};
use crate::durable::{
    self, copy_file_verified, copy_tree_verified, place_dir_no_clobber, place_file_no_clobber,
    remove_file_forced, remove_temp, remove_tree_checked, rename_retry, sync_dir, sync_parent,
    temp_in, write_new,
};
use crate::hash::{self, hash_bytes, hash_file};
use crate::node::{Inner, outcome};
use crate::paths::{display, display_raw, is_within, name_order};
use crate::policy::Action;
use crate::text::{bytes, escape_within, io_text, nanos, thousands, utc};
use crate::tools::{ListStart, RESULT_BODY_CHARS};
use crate::types::{Checkpoint, Outcome, Planned, Request, Status, StepStatus};

/// How often a cross-volume copy is made before giving up, when the original
/// keeps changing while it is being copied.
const COPY_ATTEMPTS: u32 = 3;

/// A failed call: the text for the AI and the journal step, if one was written.
struct Fail {
    body: String,
    step: Option<u32>,
}

impl Fail {
    fn new(body: String) -> Self {
        Fail { body, step: None }
    }
}

type OpResult = Result<(String, Option<u32>), Fail>;

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn parent_of(p: &Path) -> Result<&Path, Fail> {
    p.parent()
        .ok_or_else(|| Fail::new(format!("{} has no parent folder.", display(p))))
}

fn require_folder(dir: &Path) -> Result<(), Fail> {
    match fs::metadata(dir) {
        Ok(m) if m.is_dir() => Ok(()),
        Ok(_) => Err(Fail::new(format!(
            "{} is a file, not a folder.",
            display(dir)
        ))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err(Fail::new(format!(
            "The folder {} does not exist. Create it first with fs.mkdir.",
            display(dir)
        ))),
        Err(e) => Err(Fail::new(format!(
            "Could not check the folder {}: {}.",
            display(dir),
            io_text(&e)
        ))),
    }
}

/// Last check before moving or deleting an entry: it must not have become a
/// link since it was planned (section 7 item 9).
fn refuse_link_entry(meta: &fs::Metadata, shown: &str) -> Result<(), Fail> {
    if meta.file_type().is_symlink() {
        return Err(Fail::new(format!(
            "{shown} became a link (a symlink or junction) after it was checked. Galamay version 1 changes real files and folders only. Nothing was changed."
        )));
    }
    Ok(())
}

fn exists(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok()
}

fn kind_word(m: &fs::Metadata) -> &'static str {
    let t = m.file_type();
    if t.is_symlink() {
        "link"
    } else if t.is_dir() {
        "folder"
    } else if t.is_file() {
        "file"
    } else {
        "other"
    }
}

/// Most characters of a name in a listing line, escapes included. A name of
/// 255 characters that all have to be escaped (at most 8 characters each)
/// still fits, so no name a real filesystem allows is ever cut.
const LIST_NAME_CHARS: usize = 2_048;
/// Most characters of the folder's path in a listing, escapes included.
const LIST_PATH_CHARS: usize = 1_024;
/// The shortest listing line, `gone\t-\t-\tx` and its line end.
const MIN_LINE_CHARS: usize = 11;
/// More entries than any page can hold.
const MAX_PAGE_ENTRIES: usize = RESULT_BODY_CHARS / MIN_LINE_CHARS + 1;
/// Said under the lines when a name had to be cut.
const LIST_CUT_NOTE: &str = "A name that ends in … was cut: it is longer than 2,048 characters.";

/// Length in characters (Unicode scalar values), as section 5 counts.
fn chars(s: &str) -> usize {
    s.chars().count()
}

/// One entry of a listing, in the listing's order (section 6): by name as
/// `paths::name_order` compares names, then by the entry's own path, which
/// only matters for names that are not valid Unicode.
#[derive(PartialEq, Eq)]
struct ListKey {
    name: String,
    path: PathBuf,
}

impl Ord for ListKey {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        name_order(&self.name, &other.name).then_with(|| self.path.cmp(&other.path))
    }
}

impl PartialOrd for ListKey {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// The line for one entry, and whether its name had to be cut.
fn list_line(key: &ListKey) -> (String, bool) {
    let (name, cut) = escape_within(&key.name, LIST_NAME_CHARS);
    let line = match fs::symlink_metadata(&key.path) {
        Ok(m) => {
            let size = if m.is_file() {
                bytes(m.len())
            } else {
                "-".into()
            };
            format!(
                "{}\t{size}\t{}\t{name}",
                kind_word(&m),
                utc(m.modified().ok())
            )
        }
        Err(_) => format!("gone\t-\t-\t{name}"),
    };
    (line, cut)
}

/// The first two lines of a listing page.
fn list_head(shown: &str, total: u64, from: u64, count: u64, page: Option<u64>) -> String {
    let page = page
        .map(|p| format!(", which is page {p}"))
        .unwrap_or_default();
    format!(
        "{shown}: {} entries, sorted by name. This page shows {} of them, from offset {from}{page}.\ntype\tsize\tmodified\tname\n",
        thousands(total),
        thousands(count)
    )
}

/// The last line of a listing page that is not the last page.
fn list_tail(next: u64, next_page: Option<u64>) -> String {
    let page = next_page
        .map(|p| format!(" (or \"page\": {p})"))
        .unwrap_or_default();
    format!(
        "There are more entries: call fs.list with \"offset\": {next}{page} to see the next ones."
    )
}

/// Sets a file's modified time from nanoseconds since 1970.
pub(crate) fn set_mtime(p: &Path, ns: i64) -> io::Result<()> {
    let Ok(ns) = u64::try_from(ns) else {
        return Ok(());
    };
    let f = OpenOptions::new().write(true).open(p)?;
    f.set_modified(UNIX_EPOCH + Duration::from_nanos(ns))?;
    f.sync_all()
}

impl Inner {
    /// Runs a call whose verdict allows it. Never panics; every failure is an
    /// outcome with plain text.
    pub(crate) fn run(
        &mut self,
        task: &str,
        r: &Request,
        planned: &Planned,
        action: Action,
    ) -> Outcome {
        let summary = planned.summary.as_str();
        let result: OpResult = match action {
            Action::List { path, start } => self.op_list(&path, start).map(|b| (b, None)),
            Action::Stat { path } => op_stat(&path).map(|b| (b, None)),
            Action::Read {
                path,
                offset,
                max_bytes,
            } => self
                .op_read(task, &path, offset, max_bytes)
                .map(|b| (b, None)),
            Action::Mkdir { path, create } => self.op_mkdir(task, r, summary, &path, &create),
            Action::Write {
                path,
                content,
                replace: false,
            } => self.op_write_new(task, r, summary, &path, &content),
            Action::Write {
                path,
                content,
                replace: true,
            } => self.op_overwrite(task, r, summary, &path, &content),
            Action::Copy { from, to } => self.op_copy(task, r, summary, &from, &to),
            Action::Move {
                from,
                to,
                case_rename,
            } => self.op_move(task, r, summary, &from, &to, case_rename),
            Action::Delete { path } => self.op_delete(task, r, summary, &path),
        };
        match result {
            Ok((body, step)) => outcome(r, Status::Ok, body, step),
            Err(f) => outcome(r, Status::Error, f.body, f.step),
        }
    }

    // ---- reads -------------------------------------------------------------

    /// Lists one page of a folder (section 6). A page holds the entries, in
    /// order, that fit in one result body, so nothing is ever cut; it says
    /// the exact offset of the first entry it does not show. Only the
    /// entries up to the end of the page asked for are kept in memory.
    fn op_list(&self, path: &Path, start: ListStart) -> Result<String, Fail> {
        let (shown, _) = escape_within(&display_raw(path), LIST_PATH_CHARS);
        let meta = fs::metadata(path)
            .map_err(|e| Fail::new(format!("Could not list {shown}: {}.", io_text(&e))))?;
        if !meta.is_dir() {
            return Err(Fail::new(format!(
                "{shown} is a file, not a folder. Use fs.stat or fs.read for files."
            )));
        }
        let keep = match start {
            ListStart::Page(p) => p.saturating_mul(MAX_PAGE_ENTRIES as u64),
            ListStart::Offset(o) => o.saturating_add(MAX_PAGE_ENTRIES as u64),
        };
        let keep = usize::try_from(keep).unwrap_or(usize::MAX);
        // Keep only the first `keep` names in sort order, so a huge folder
        // never sits in memory.
        let mut heap: BinaryHeap<ListKey> = BinaryHeap::new();
        let mut total: u64 = 0;
        let entries = fs::read_dir(path)
            .map_err(|e| Fail::new(format!("Could not list {shown}: {}.", io_text(&e))))?;
        for entry in entries {
            let entry = entry
                .map_err(|e| Fail::new(format!("Could not list {shown}: {}.", io_text(&e))))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            heap.push(ListKey {
                name,
                path: entry.path(),
            });
            if heap.len() > keep {
                heap.pop();
            }
            total += 1;
        }
        let sorted = heap.into_sorted_vec();
        if total == 0 {
            return match start {
                ListStart::Page(1) | ListStart::Offset(0) => Ok(format!("{shown} is empty.")),
                ListStart::Page(p) => Err(Fail::new(format!(
                    "Page {} does not exist: {shown} is empty.",
                    thousands(p)
                ))),
                ListStart::Offset(o) => Err(Fail::new(format!(
                    "Offset {} is past the end: {shown} is empty.",
                    thousands(o)
                ))),
            };
        }
        // The room for the lines: one body, less the longest first line,
        // last line and note this listing can have (every number in them
        // is at most `total + 1`).
        let big = total.saturating_add(1);
        let room = RESULT_BODY_CHARS
            .saturating_sub(chars(&list_head(&shown, total, big, big, Some(big))))
            .saturating_sub(chars(&list_tail(big, Some(big))) + 1)
            .saturating_sub(chars(LIST_CUT_NOTE) + 1);
        let fill = |from: usize| -> (Vec<String>, bool) {
            let mut lines = Vec::new();
            let mut used = 0usize;
            let mut cut = false;
            for key in sorted.iter().skip(from) {
                let (line, shortened) = list_line(key);
                let n = chars(&line) + 1;
                // A page always shows at least one entry, so paging never
                // stalls; names are cut short enough that one always fits.
                if !lines.is_empty() && used + n > room {
                    break;
                }
                used += n;
                cut |= shortened;
                lines.push(line);
            }
            (lines, cut)
        };
        let len = sorted.len();
        let (from, page) = match start {
            ListStart::Offset(o) => {
                let from = usize::try_from(o).unwrap_or(usize::MAX);
                if o >= total || from >= len {
                    return Err(Fail::new(format!(
                        "Offset {o} is past the end: {shown} has {} entries, so offsets go from 0 to {}.",
                        thousands(total),
                        total - 1
                    )));
                }
                (from, None)
            }
            ListStart::Page(p) => {
                // Pages are counted from the first entry, each as full as
                // it can be, so page n+1 starts where page n ends.
                let mut from = 0usize;
                let mut n = 1u64;
                while n < p && from < len {
                    from += fill(from).0.len();
                    n += 1;
                }
                if from >= len {
                    // `n - 1` pages were filled before the entries ran out.
                    let pages = n - 1;
                    return Err(Fail::new(format!(
                        "Page {} does not exist: {shown} has {} entries, which fill {} page{}.",
                        thousands(p),
                        thousands(total),
                        thousands(pages),
                        if pages == 1 { "" } else { "s" }
                    )));
                }
                (from, Some(p))
            }
        };
        let (lines, cut) = fill(from);
        let next = from + lines.len();
        let mut out = list_head(&shown, total, from as u64, lines.len() as u64, page);
        for l in &lines {
            out.push_str(l);
            out.push('\n');
        }
        if cut {
            out.push_str(LIST_CUT_NOTE);
            out.push('\n');
        }
        if (next as u64) < total {
            out.push_str(&list_tail(next as u64, page.map(|p| p + 1)));
        }
        let out = out.trim_end().to_string();
        debug_assert!(chars(&out) <= RESULT_BODY_CHARS);
        Ok(out)
    }

    /// Reads one page of a text file (section 6): at most `max_bytes` bytes
    /// from `offset`, never splitting a character. Only that page (plus up to
    /// three bytes before it) is read from disk.
    fn op_read(
        &self,
        task: &str,
        path: &Path,
        offset: u64,
        max_bytes: u64,
    ) -> Result<String, Fail> {
        let shown = display(path);
        let fail_io = |e: io::Error| Fail::new(format!("Could not read {shown}: {}.", io_text(&e)));
        let meta = fs::metadata(path).map_err(fail_io)?;
        if meta.is_dir() {
            return Err(Fail::new(format!(
                "{shown} is a folder. Use fs.list to see what is in it."
            )));
        }
        if !meta.is_file() {
            return Err(Fail::new(format!("{shown} is not a regular file.")));
        }
        let mut f = File::open(path).map_err(fail_io)?;
        let size = f.metadata().map(|m| m.len()).unwrap_or(meta.len());
        if offset > size {
            return Err(Fail::new(format!(
                "Offset {offset} is past the end of {shown}, which has {size} bytes. Offsets go from 0 to {size}."
            )));
        }
        let lead_len = offset.min(3);
        f.seek(SeekFrom::Start(offset - lead_len))
            .map_err(fail_io)?;
        let mut all = Vec::new();
        f.take(lead_len + max_bytes)
            .read_to_end(&mut all)
            .map_err(fail_io)?;
        let split = usize::try_from(lead_len).unwrap_or(0).min(all.len());
        let (lead, buf) = all.split_at(split);
        let more = offset + (buf.len() as u64) < size;
        let n = match utf8_page(lead, buf, offset, more) {
            Ok(n) => n,
            Err(PageError::InsideChar { nearest }) => {
                return Err(Fail::new(format!(
                    "Offset {offset} falls inside a character of {shown}. The nearest offset where a character starts is {nearest}."
                )));
            }
            Err(PageError::TooSmall { need }) => {
                return Err(Fail::new(format!(
                    "The character at offset {offset} of {shown} takes {need} bytes, more than max_bytes ({max_bytes}). Use a max_bytes of at least {need}."
                )));
            }
            Err(PageError::Invalid) => {
                return Err(Fail::new(format!(
                    "{shown} is not a UTF-8 text file (it may be binary or use another encoding), so its content is not shown. It is a file of {}, modified {}.",
                    bytes(size),
                    utc(meta.modified().ok())
                )));
            }
        };
        let text = std::str::from_utf8(&buf[..n]).unwrap_or_default();
        if n > 0 {
            // Section 7 item 8: returning content taints the task. Recorded
            // before the content leaves, so a failure here returns nothing.
            self.db.set_tainted(task).map_err(|e| {
                Fail::new(format!(
                    "The content of {shown} was not returned because Galamay could not record that it was read: {e}"
                ))
            })?;
        }
        let end = offset + n as u64;
        let header = if size == 0 {
            format!("{shown} is empty (0 bytes).")
        } else if n == 0 {
            format!(
                "{shown} has {size} bytes in total. Offset {offset} is the end of the file; there is nothing more to read."
            )
        } else if end < size {
            format!(
                "{shown} has {size} bytes in total. This is bytes {offset} to {end} (byte {end} not included). More remains: call fs.read with \"offset\": {end}."
            )
        } else {
            format!(
                "{shown} has {size} bytes in total. This is bytes {offset} to {end} (byte {end} not included), the end of the file."
            )
        };
        Ok(format!("{header}\n{text}"))
    }

    // ---- the journal skeleton ---------------------------------------------

    fn begin(
        &mut self,
        task: &str,
        r: &Request,
        summary: &str,
        rec: &OpRecord,
        progress: Option<&Progress>,
    ) -> Result<(i64, u32), Fail> {
        let res = self
            .db
            .insert_pending(task, &r.id, &r.tool, summary, rec, progress)
            .map_err(|e| {
                Fail::new(format!(
                    "Galamay could not record this change in its journal, so it did not make it. {e}"
                ))
            })?;
        self.cp(Checkpoint::Pending);
        Ok(res)
    }

    fn fail_row(&self, id: i64, step: u32, rec: &OpRecord, body: String) -> Fail {
        // If this update fails the row stays pending and recovery settles it.
        let _ = self
            .db
            .update(id, StepStatus::Failed, rec, None, Some(&body));
        Fail {
            body,
            step: Some(step),
        }
    }

    fn finish_row(&self, id: i64, step: u32, rec: &OpRecord, body: String) -> OpResult {
        self.cp(Checkpoint::Applied);
        match self.db.update(id, StepStatus::Done, rec, None, None) {
            Ok(()) => Ok((body, Some(step))),
            Err(e) => Err(Fail {
                body: format!(
                    "The change was made, but Galamay could not mark it finished in its journal ({e}). It will check this step the next time it starts."
                ),
                step: Some(step),
            }),
        }
    }

    // ---- changes -------------------------------------------------------------

    fn op_mkdir(
        &mut self,
        task: &str,
        r: &Request,
        summary: &str,
        path: &Path,
        create: &[PathBuf],
    ) -> OpResult {
        let shown = display(path);
        if create.is_empty() {
            return match fs::symlink_metadata(path) {
                Ok(m) if m.is_dir() => Ok((
                    format!("The folder {shown} already exists. Nothing was changed."),
                    None,
                )),
                Ok(_) => Err(Fail::new(format!(
                    "{shown} already exists and is a file, not a folder."
                ))),
                Err(e) => Err(Fail::new(format!(
                    "Could not create {shown}: {}.",
                    io_text(&e)
                ))),
            };
        }
        let mut rec = OpRecord::Mkdir {
            path: s(path),
            created: create.iter().map(|p| s(p)).collect(),
        };
        let (id, step) = self.begin(task, r, summary, &rec, None)?;
        let mut made: Vec<PathBuf> = Vec::new();
        let mut error: Option<String> = None;
        for (i, d) in create.iter().enumerate() {
            match fs::create_dir(d) {
                Ok(()) => {
                    sync_parent(d);
                    made.push(d.clone());
                }
                Err(e)
                    if e.kind() == io::ErrorKind::AlreadyExists
                        && i + 1 < create.len()
                        && fs::symlink_metadata(d).is_ok_and(|m| m.is_dir()) =>
                {
                    // Someone else made this parent meanwhile; it is not ours.
                }
                Err(e) => {
                    error = Some(format!("Could not create {}: {}.", display(d), io_text(&e)));
                    break;
                }
            }
        }
        if let Some(msg) = error {
            // Take back the folders this call made (they are empty).
            let mut left: Vec<String> = Vec::new();
            for d in made.iter().rev() {
                if fs::remove_dir(d).is_err() {
                    left.push(s(d));
                }
            }
            if left.is_empty() {
                return Err(self.fail_row(id, step, &rec, format!("{msg} Nothing was changed.")));
            }
            left.reverse();
            rec = OpRecord::Mkdir {
                path: s(path),
                created: left,
            };
            let _ = self.db.update(id, StepStatus::Done, &rec, None, Some(&msg));
            return Err(Fail {
                body: format!("{msg} Some folders were created; undo removes them."),
                step: Some(step),
            });
        }
        rec = OpRecord::Mkdir {
            path: s(path),
            created: made.iter().map(|p| s(p)).collect(),
        };
        let extra = made.len().saturating_sub(1);
        let body = if extra == 0 {
            format!("Created the folder {shown}.")
        } else {
            format!(
                "Created the folder {shown} and {extra} parent folder{}.",
                if extra == 1 { "" } else { "s" }
            )
        };
        self.finish_row(id, step, &rec, body)
    }

    fn op_write_new(
        &mut self,
        task: &str,
        r: &Request,
        summary: &str,
        path: &Path,
        content: &str,
    ) -> OpResult {
        let shown = display(path);
        let parent = parent_of(path)?;
        require_folder(parent)?;
        if let Ok(m) = fs::symlink_metadata(path) {
            return Err(Fail::new(if m.is_dir() {
                format!("{shown} is an existing folder. Nothing was changed.")
            } else {
                format!(
                    "{shown} already exists. Galamay never replaces a file silently: pass \"overwrite\": true to replace it (the old content is kept for undo). Nothing was changed."
                )
            }));
        }
        let data = content.as_bytes();
        let temp = temp_in(parent);
        let rec = OpRecord::WriteNew {
            path: s(path),
            hash: hash_bytes(data),
            temp: s(&temp),
        };
        let (id, step) = self.begin(task, r, summary, &rec, None)?;
        if let Err(e) = write_new(&temp, data) {
            remove_temp(&temp);
            return Err(self.fail_row(
                id,
                step,
                &rec,
                format!(
                    "Could not write {shown}: {}. Nothing was changed.",
                    io_text(&e)
                ),
            ));
        }
        if let Err(e) = place_file_no_clobber(&temp, path) {
            remove_temp(&temp);
            let msg = if e.kind() == io::ErrorKind::AlreadyExists {
                format!(
                    "{shown} appeared while Galamay was writing it, so Galamay did not replace it. Nothing was changed."
                )
            } else {
                format!(
                    "Could not write {shown}: {}. Nothing was changed.",
                    io_text(&e)
                )
            };
            return Err(self.fail_row(id, step, &rec, msg));
        }
        sync_dir(parent);
        self.finish_row(
            id,
            step,
            &rec,
            format!(
                "Wrote {} to the new file {shown}.",
                bytes(data.len() as u64)
            ),
        )
    }

    fn op_overwrite(
        &mut self,
        task: &str,
        r: &Request,
        summary: &str,
        path: &Path,
        content: &str,
    ) -> OpResult {
        let shown = display(path);
        let parent = parent_of(path)?;
        let meta = fs::symlink_metadata(path)
            .map_err(|e| Fail::new(format!("Could not replace {shown}: {}.", io_text(&e))))?;
        if !meta.is_file() {
            return Err(Fail::new(format!(
                "{shown} is not a file. Nothing was changed."
            )));
        }
        if meta.permissions().readonly() {
            return Err(Fail::new(format!(
                "{shown} is read-only, so Galamay will not replace it. Nothing was changed."
            )));
        }
        let stamp = |m: &fs::Metadata| (m.len(), m.modified().ok());
        let before = stamp(&meta);
        let old_blob = self.store_blob(path).map_err(|e| {
            Fail::new(format!(
                "Could not save the current content of {shown} before replacing it ({}), so nothing was changed.",
                io_text(&e)
            ))
        })?;
        let unchanged = || fs::symlink_metadata(path).is_ok_and(|m| stamp(&m) == before);
        if !unchanged() {
            return Err(Fail::new(format!(
                "{shown} changed while Galamay was saving its current content. Nothing was changed; try again."
            )));
        }
        let data = content.as_bytes();
        let temp = temp_in(parent);
        let rec = OpRecord::Overwrite {
            path: s(path),
            old_blob,
            old_mtime_ns: meta
                .modified()
                .ok()
                .and_then(nanos)
                .and_then(|n| i64::try_from(n).ok()),
            new_hash: hash_bytes(data),
            temp: s(&temp),
        };
        let (id, step) = self.begin(task, r, summary, &rec, None)?;
        if let Err(e) = write_new(&temp, data) {
            remove_temp(&temp);
            return Err(self.fail_row(
                id,
                step,
                &rec,
                format!(
                    "Could not replace {shown}: {}. Nothing was changed.",
                    io_text(&e)
                ),
            ));
        }
        if !unchanged() {
            remove_temp(&temp);
            return Err(self.fail_row(
                id,
                step,
                &rec,
                format!("{shown} changed just before Galamay replaced it. Nothing was changed; try again."),
            ));
        }
        if let Err(e) = rename_retry(&temp, path) {
            remove_temp(&temp);
            return Err(self.fail_row(
                id,
                step,
                &rec,
                format!(
                    "Could not replace {shown}: {}. Nothing was changed.",
                    io_text(&e)
                ),
            ));
        }
        sync_dir(parent);
        self.finish_row(
            id,
            step,
            &rec,
            format!(
                "Replaced the content of {shown} with {}. The old content is saved; undo restores it.",
                bytes(data.len() as u64)
            ),
        )
    }

    fn op_copy(
        &mut self,
        task: &str,
        r: &Request,
        summary: &str,
        from: &Path,
        to: &Path,
    ) -> OpResult {
        let (fs_, ts) = (display(from), display(to));
        let meta = fs::metadata(from)
            .map_err(|e| Fail::new(format!("Could not copy {fs_}: {}.", io_text(&e))))?;
        if meta.is_dir() {
            return Err(Fail::new(format!(
                "fs.copy copies one file, and {fs_} is a folder. Nothing was changed."
            )));
        }
        if !meta.is_file() {
            return Err(Fail::new(format!("{fs_} is not a regular file.")));
        }
        if exists(to) {
            return Err(Fail::new(format!(
                "{ts} already exists. fs.copy never replaces anything. Nothing was changed."
            )));
        }
        let parent = parent_of(to)?;
        require_folder(parent)?;
        let temp = temp_in(parent);
        let mut rec = OpRecord::Copy {
            from: s(from),
            to: s(to),
            temp: s(&temp),
            hash: None,
        };
        let (id, step) = self.begin(task, r, summary, &rec, None)?;
        let chunk = || self.cp(Checkpoint::CopyChunk);
        // Copied whole: attributes and, on Windows, the Mark of the Web stay.
        let h = match copy_file_verified(from, &temp, true, &chunk) {
            Ok(h) => h,
            Err(e) => {
                return Err(self.fail_row(
                    id,
                    step,
                    &rec,
                    format!(
                        "Could not copy {fs_}: {}. Nothing was changed.",
                        io_text(&e)
                    ),
                ));
            }
        };
        rec = OpRecord::Copy {
            from: s(from),
            to: s(to),
            temp: s(&temp),
            hash: Some(h),
        };
        if let Err(e) = self.db.update(id, StepStatus::Pending, &rec, None, None) {
            remove_temp(&temp);
            return Err(self.fail_row(
                id,
                step,
                &rec,
                format!("Galamay could not record the copy in its journal, so it removed it again ({e}). Nothing was changed."),
            ));
        }
        if let Err(e) = place_file_no_clobber(&temp, to) {
            remove_temp(&temp);
            let msg = if e.kind() == io::ErrorKind::AlreadyExists {
                format!(
                    "{ts} appeared while Galamay was copying, so Galamay did not replace it. Nothing was changed."
                )
            } else {
                format!(
                    "Could not copy to {ts}: {}. Nothing was changed.",
                    io_text(&e)
                )
            };
            return Err(self.fail_row(id, step, &rec, msg));
        }
        sync_dir(parent);
        self.finish_row(
            id,
            step,
            &rec,
            format!("Copied {fs_} to {ts} ({}).", bytes(meta.len())),
        )
    }

    fn op_move(
        &mut self,
        task: &str,
        r: &Request,
        summary: &str,
        from: &Path,
        to: &Path,
        case_rename: bool,
    ) -> OpResult {
        let (fs_, ts) = (display(from), display(to));
        let meta = fs::symlink_metadata(from)
            .map_err(|e| Fail::new(format!("Could not move {fs_}: {}.", io_text(&e))))?;
        refuse_link_entry(&meta, &fs_)?;
        let is_dir = meta.is_dir();
        if !case_rename {
            let into_itself = is_dir
                && (is_within(to, from)
                    || crate::paths::inside_by_identity(to, from).map_err(|e| {
                        Fail::new(format!(
                            "Could not check that {ts} is not inside {fs_} ({}). Nothing was changed.",
                            io_text(&e)
                        ))
                    })?);
            if into_itself {
                return Err(Fail::new(format!(
                    "Cannot move the folder {fs_} into itself. Nothing was changed."
                )));
            }
            if exists(to) {
                return Err(Fail::new(format!(
                    "{ts} already exists. fs.move never replaces anything. Nothing was changed."
                )));
            }
            require_folder(parent_of(to)?)?;
        }
        let mut rec = OpRecord::Move {
            from: s(from),
            to: s(to),
            is_dir,
            case_rename,
            fingerprint: None,
        };
        let (id, step) = self.begin(task, r, summary, &rec, Some(&Progress::Rename))?;
        let note = if case_rename {
            match rename_retry(from, to) {
                Ok(()) => {
                    sync_parent(to);
                    None
                }
                Err(e) => {
                    return Err(self.fail_row(
                        id,
                        step,
                        &rec,
                        format!(
                            "Could not rename {fs_}: {}. Nothing was changed.",
                            io_text(&e)
                        ),
                    ));
                }
            }
        } else {
            match self.relocate(id, StepStatus::Pending, &rec, from, to, is_dir) {
                Ok(note) => note,
                Err(msg) => {
                    return Err(self.fail_row(
                        id,
                        step,
                        &rec,
                        format!("Could not move {fs_} to {ts}: {msg}. Nothing was changed."),
                    ));
                }
            }
        };
        rec = OpRecord::Move {
            from: s(from),
            to: s(to),
            is_dir,
            case_rename,
            fingerprint: hash::fingerprint(to, is_dir).ok(),
        };
        let mut body = format!("Moved {fs_} to {ts}.");
        if let Some(n) = note {
            body.push(' ');
            body.push_str(&n);
        }
        self.finish_row(id, step, &rec, body)
    }

    fn op_delete(&mut self, task: &str, r: &Request, summary: &str, path: &Path) -> OpResult {
        let shown = display(path);
        let meta = fs::symlink_metadata(path)
            .map_err(|e| Fail::new(format!("Could not delete {shown}: {}.", io_text(&e))))?;
        refuse_link_entry(&meta, &shown)?;
        let is_dir = meta.is_dir();
        let name = path
            .file_name()
            .ok_or_else(|| Fail::new(format!("{shown} cannot be deleted.")))?;
        let bin = self.trash.join(durable::token());
        let dst = bin.join(name);
        let mut rec = OpRecord::Delete {
            path: s(path),
            trash: s(&dst),
            is_dir,
            fingerprint: None,
        };
        let (id, step) = self.begin(task, r, summary, &rec, Some(&Progress::Rename))?;
        if let Err(e) = fs::create_dir(&bin) {
            return Err(self.fail_row(
                id,
                step,
                &rec,
                format!(
                    "Could not prepare Galamay's trash: {}. Nothing was changed.",
                    io_text(&e)
                ),
            ));
        }
        sync_dir(&self.trash);
        let note = match self.relocate(id, StepStatus::Pending, &rec, path, &dst, is_dir) {
            Ok(n) => n,
            Err(msg) => {
                let _ = fs::remove_dir(&bin);
                return Err(self.fail_row(
                    id,
                    step,
                    &rec,
                    format!("Could not delete {shown}: {msg}. Nothing was changed."),
                ));
            }
        };
        rec = OpRecord::Delete {
            path: s(path),
            trash: s(&dst),
            is_dir,
            fingerprint: hash::fingerprint(&dst, is_dir).ok(),
        };
        let mut body = format!("Moved {shown} to Galamay's trash. Undo puts it back.");
        if let Some(n) = note {
            body.push(' ');
            body.push_str(&n);
        }
        self.finish_row(id, step, &rec, body)
    }

    // ---- moving things, across volumes if needed ------------------------------

    /// Moves `src` to `dst` (which must not exist). A rename when both are on
    /// the same volume; otherwise copy, verify by SHA-256, record, then remove
    /// the source, with each stage committed to the row first so recovery can
    /// finish or take back an interrupted move. Returns a note when some of
    /// the source could not be removed after a complete copy.
    pub(crate) fn relocate(
        &self,
        id: i64,
        status: StepStatus,
        rec: &OpRecord,
        src: &Path,
        dst: &Path,
        is_dir: bool,
    ) -> Result<Option<String>, String> {
        if !self.opts.force_copy_moves {
            let r = if is_dir {
                place_dir_no_clobber(src, dst)
            } else {
                place_file_no_clobber(src, dst)
            };
            match r {
                Ok(()) => {
                    sync_parent(dst);
                    sync_parent(src);
                    return Ok(None);
                }
                Err(e) if durable::is_cross_device(&e) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    return Err("something with that name appeared at the target meanwhile".into());
                }
                Err(e) => return Err(io_text(&e)),
            }
        }
        let parent = dst
            .parent()
            .ok_or_else(|| "the target has no parent folder".to_string())?;
        let reset_progress = || {
            let _ = self
                .db
                .update(id, status, rec, Some(&Progress::Rename), None);
        };
        // Copy and verify. If the original is edited while it is being
        // copied, the copy is thrown away and made again, a few times at most.
        let mut attempt = 0;
        let temp = loop {
            let temp = temp_in(parent);
            self.db
                .update(
                    id,
                    status,
                    rec,
                    Some(&Progress::Copying { temp: s(&temp) }),
                    None,
                )
                .map_err(|e| format!("Galamay could not record progress in its journal ({e})"))?;
            let chunk = || self.cp(Checkpoint::CopyChunk);
            let copied = if is_dir {
                copy_tree_verified(src, &temp, &chunk)
            } else {
                copy_file_verified(src, &temp, true, &chunk).map(|_| ())
            };
            match copied {
                Ok(()) => break temp,
                Err(e) => {
                    remove_temp(&temp);
                    if durable::is_changed(&e) && attempt < COPY_ATTEMPTS - 1 {
                        attempt += 1;
                        continue;
                    }
                    reset_progress();
                    return Err(if durable::is_changed(&e) {
                        "it kept changing while Galamay was copying it to the other drive. Try again when nothing is editing it".into()
                    } else {
                        io_text(&e)
                    });
                }
            }
        };
        let reset = |why: String| {
            remove_temp(&temp);
            reset_progress();
            why
        };
        // Everything must be removable from the old place before anything is
        // placed at the new one, so a file held open by another program
        // cannot leave the item half at each place.
        if let Err((p, e)) = durable::check_removable(src) {
            return Err(reset(format!(
                "{} cannot be removed from the old place now ({})",
                display(&p),
                io_text(&e)
            )));
        }
        let src_read_only =
            !is_dir && fs::symlink_metadata(src).is_ok_and(|m| m.permissions().readonly());
        let placed = if is_dir {
            place_dir_no_clobber(&temp, dst)
        } else {
            place_file_no_clobber(&temp, dst)
        };
        if let Err(e) = placed {
            return Err(reset(if e.kind() == io::ErrorKind::AlreadyExists {
                "something with that name appeared at the target meanwhile".into()
            } else {
                io_text(&e)
            }));
        }
        if src_read_only {
            let _ = durable::set_read_only(dst, true);
        }
        sync_dir(parent);
        if let Err(e) = self
            .db
            .update(id, status, rec, Some(&Progress::Copied), None)
        {
            // The copy is complete and identical; take it back so the journal
            // and the disk agree.
            if is_dir {
                let _ = durable::remove_tree(dst);
            } else {
                let _ = remove_file_forced(dst);
            }
            return Err(reset(format!(
                "Galamay could not record progress in its journal ({e})"
            )));
        }
        self.cp(Checkpoint::Copied);
        // Remove the original, each file only if it still matches its copy.
        let kept = if is_dir {
            remove_tree_checked(src, Some(dst)).unwrap_or_else(|_| vec![src.to_path_buf()])
        } else if hash_file(src)
            .ok()
            .is_some_and(|a| hash_file(dst).ok() == Some(a))
            && remove_file_forced(src).is_ok()
        {
            Vec::new()
        } else {
            vec![src.to_path_buf()]
        };
        sync_parent(src);
        if kept.is_empty() {
            return Ok(None);
        }
        // Something changed or could not be removed: put back what was
        // removed and take the copy away, so the original is as it was.
        match durable::restore_from_copy(src, dst, is_dir) {
            Ok(()) => {
                sync_parent(dst);
                reset_progress();
                Err(format!(
                    "{} changed or could not be removed from the old place, so everything was put back as it was",
                    display(&kept[0])
                ))
            }
            Err(e) => Ok(Some(format!(
                "The copy is complete, but {} could not be removed from the old place, and putting the rest back failed ({}). The item is now partly at both places.",
                display(&kept[0]),
                io_text(&e)
            ))),
        }
    }

    // ---- blob store ----------------------------------------------------------

    /// Saves a file's content in the blob store under its SHA-256 (written to
    /// a temporary name, flushed, verified, then renamed). Returns the hash.
    pub(crate) fn store_blob(&self, src: &Path) -> io::Result<String> {
        let tmp = temp_in(&self.blobs);
        let h = copy_file_verified(src, &tmp, false, &|| {})?;
        let dir = self.blobs.join(&h[..2]);
        fs::create_dir_all(&dir)?;
        let fin = dir.join(&h);
        if hash_file(&fin).is_ok_and(|x| x == h) {
            let _ = fs::remove_file(&tmp);
        } else {
            // A damaged blob is replaced in one rename, never removed first,
            // so there is no moment without a blob under this name.
            let mut placed = rename_retry(&tmp, &fin);
            if placed.is_err() && fs::symlink_metadata(&fin).is_ok_and(|m| m.is_file()) {
                // A read-only damaged blob cannot be replaced by a rename on
                // Windows; make it writable and try once more.
                let _ = durable::set_read_only(&fin, false);
                placed = rename_retry(&tmp, &fin);
            }
            if let Err(e) = placed {
                let _ = fs::remove_file(&tmp);
                return Err(e);
            }
            sync_dir(&dir);
        }
        sync_dir(&self.blobs);
        Ok(h)
    }

    /// Where a blob lives, if the hash is well formed.
    pub(crate) fn blob_path(&self, h: &str) -> Option<PathBuf> {
        if h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()) {
            Some(self.blobs.join(&h[..2]).join(h))
        } else {
            None
        }
    }
}

/// Why a page of a file cannot be returned as text.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum PageError {
    /// The offset is inside a character; `nearest` is the closest offset
    /// where a character starts.
    InsideChar { nearest: u64 },
    /// `max_bytes` is smaller than the character at the offset.
    TooSmall { need: usize },
    /// Not UTF-8.
    Invalid,
}

fn utf8_len(lead: u8) -> usize {
    match lead {
        0x00..=0x7f => 1,
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => 0,
    }
}

/// How many bytes of `buf` (read at `offset`) form whole UTF-8 characters.
/// `lead` holds up to three bytes just before `offset`; `more` says whether
/// the file continues after `buf`.
pub(crate) fn utf8_page(
    lead: &[u8],
    buf: &[u8],
    offset: u64,
    more: bool,
) -> Result<usize, PageError> {
    let is_cont = |b: u8| b & 0xc0 == 0x80;
    if buf.first().is_some_and(|b| is_cont(*b)) {
        let k = lead.len();
        let Some(i) = lead.iter().rposition(|b| !is_cont(*b)) else {
            return Err(PageError::Invalid);
        };
        let len = utf8_len(lead[i]) as u64;
        let start = offset - (k - i) as u64;
        let end = start + len;
        if len < 2 || end <= offset {
            return Err(PageError::Invalid);
        }
        let nearest = if offset - start <= end - offset {
            start
        } else {
            end
        };
        return Err(PageError::InsideChar { nearest });
    }
    match std::str::from_utf8(buf) {
        Ok(_) => Ok(buf.len()),
        // The page limit cut a character: move the cut back to its start.
        Err(e) if more && e.error_len().is_none() => {
            let n = e.valid_up_to();
            if n == 0 {
                Err(PageError::TooSmall {
                    need: utf8_len(buf[0]).max(2),
                })
            } else {
                Ok(n)
            }
        }
        Err(_) => Err(PageError::Invalid),
    }
}

fn op_stat(path: &Path) -> Result<String, Fail> {
    let shown = display(path);
    let m = fs::metadata(path).map_err(|e| {
        Fail::new(if e.kind() == io::ErrorKind::NotFound {
            format!("{shown} does not exist.")
        } else {
            format!("Could not get details of {shown}: {}.", io_text(&e))
        })
    })?;
    let size = if m.is_file() {
        bytes(m.len())
    } else {
        "-".into()
    };
    Ok(format!(
        "{shown}\ntype: {}\nsize: {size}\nmodified: {}\nread-only: {}",
        kind_word(&m),
        utc(m.modified().ok()),
        if m.permissions().readonly() {
            "yes"
        } else {
            "no"
        }
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_too_long_for_any_page_is_cut_and_still_fits_with_the_longest_head() {
        // No real filesystem allows such a name; the cut exists so that a
        // page always has room for at least one entry.
        let key = ListKey {
            name: "\u{202E}".repeat(5_000),
            path: PathBuf::from("/no/such/place/for/galamay/tests"),
        };
        let (line, cut) = list_line(&key);
        assert!(cut);
        assert!(line.starts_with("gone\t-\t-\t\\u{202E}"), "{}", &line[..40]);
        assert!(line.ends_with('…'));
        assert!(!line.contains('\u{202E}'));
        let path = "/".to_string() + &"\u{2066}".repeat(5_000);
        let (shown, _) = escape_within(&path, LIST_PATH_CHARS);
        let big = u64::MAX - 1;
        let worst = chars(&list_head(&shown, big, big, big, Some(big)))
            + chars(&list_tail(big, Some(big)))
            + chars(LIST_CUT_NOTE)
            + chars(&line)
            + 3;
        assert!(worst <= RESULT_BODY_CHARS, "{worst}");
        // A name of 255 characters that all need escaping is not cut.
        let key = ListKey {
            name: "\u{202E}".repeat(255),
            path: key.path,
        };
        assert!(!list_line(&key).1);
    }

    #[test]
    fn read_page_never_splits_a_character_at_the_end() {
        // "aé€" = 61 | c3 a9 | e2 82 ac
        let all = "aé€".as_bytes();
        assert_eq!(utf8_page(&[], &all[..2], 0, true), Ok(1));
        assert_eq!(utf8_page(&[], &all[..4], 0, true), Ok(3));
        assert_eq!(utf8_page(&[], &all[..5], 0, true), Ok(3));
        assert_eq!(utf8_page(&[], all, 0, false), Ok(6));
    }

    #[test]
    fn read_offset_inside_a_character_names_the_nearest_start() {
        let all = "a\u{1F600}b".as_bytes(); // 61 | f0 9f 98 80 | 62
        // Offset 2 is one byte into the 4-byte character: nearest start is 1.
        assert_eq!(
            utf8_page(&all[..2], &all[2..], 2, false),
            Err(PageError::InsideChar { nearest: 1 })
        );
        // Offset 4 is three bytes in: the next character (at 5) is nearer.
        assert_eq!(
            utf8_page(&all[1..4], &all[4..], 4, false),
            Err(PageError::InsideChar { nearest: 5 })
        );
        // A tie goes back to the start, so nothing is skipped.
        assert_eq!(
            utf8_page(&all[..3], &all[3..], 3, false),
            Err(PageError::InsideChar { nearest: 1 })
        );
    }

    #[test]
    fn read_max_bytes_smaller_than_one_character_is_an_error() {
        let all = "\u{1F600}".as_bytes();
        assert_eq!(
            utf8_page(&[], &all[..3], 0, true),
            Err(PageError::TooSmall { need: 4 })
        );
    }

    #[test]
    fn read_invalid_utf8_is_refused() {
        assert_eq!(
            utf8_page(&[], &[0xff, 0x41], 0, false),
            Err(PageError::Invalid)
        );
        // A character cut by the end of the file is invalid, not a page cut.
        assert_eq!(
            utf8_page(&[], &[0x41, 0xc3], 0, false),
            Err(PageError::Invalid)
        );
        // Continuation bytes with no start byte before them.
        assert_eq!(
            utf8_page(&[0x80, 0x80, 0x80], &[0x80], 3, false),
            Err(PageError::Invalid)
        );
    }
}
