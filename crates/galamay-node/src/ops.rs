//! Running the tools, with the write-ahead journal (section 8).

use std::collections::BinaryHeap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use crate::db::{NewRow, OpRecord, Progress};
use crate::durable::{
    self, copy_file_verified, copy_tree_verified, place_dir_no_clobber, place_file_no_clobber,
    remove_temp, rename_retry, rename_while, sync_dir, sync_parent, temp_in, write_new,
};
use crate::fault;
use crate::find;
use crate::hash::{self, hash_bytes, hash_file};
use crate::media::Sniffed;
use crate::node::{Inner, outcome};
use crate::paths::{display, display_full, entry_order, is_within};
use crate::policy::Action;
use crate::text::{bytes, cut_shown_end, io_text, nanos, quote, shown_os, thousands, utc};
use crate::tools::RESULT_BODY_CHARS;
use crate::types::{AllowedBy, Checkpoint, Outcome, Planned, Request, Status, StepStatus};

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

mod archive;
mod changes;
mod extra;
mod files;
mod gitops;
mod reads;
mod worktree;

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

/// Largest file `fs.read` reads by lines (it counts lines from the start).
const READ_LINES_FILE_MAX: u64 = 64 * 1024 * 1024;
/// Most characters of numbered lines in one `fs.read` by lines, leaving room
/// in the result body for its first line and notes.
const READ_LINES_CHARS: usize = 6_800;
/// Longest line `fs.read` by lines shows whole, in characters.
const LINE_CHARS: usize = 2_000;
/// Largest file `fs.search` reads.
const SEARCH_FILE_MAX: u64 = 4 * 1024 * 1024;
/// Most files one `fs.search` reads.
const SEARCH_FILES_MAX: u64 = 20_000;
/// Most bytes one `fs.search` reads in all.
const SEARCH_BYTES_MAX: u64 = 256 * 1024 * 1024;
/// Most characters of a matching line shown, around the match.
const MATCH_CHARS: usize = 300;

/// The state of one `fs.search`.
struct Search {
    want: Vec<char>,
    /// With `regex`: the expression, used instead of `want`.
    re: Option<regex::Regex>,
    ignore_case: bool,
    /// For `fs.outline`: the lines that define something, or this name.
    defines: Option<Option<String>>,
    offset: u64,
    total: u64,
    /// The result lines from `offset` on, at most a page's worth.
    lines: Vec<String>,
    files: u64,
    not_searched: u64,
    read: u64,
    stopped: bool,
}

impl Search {
    /// Searches one file; `rel` is how its path is shown.
    fn file(&mut self, path: &Path, rel: &str) {
        let definitions = if self.defines.is_some() {
            match crate::outline::for_file(path) {
                Some(d) => Some(d),
                None => return,
            }
        } else {
            None
        };
        if self.files >= SEARCH_FILES_MAX || self.read >= SEARCH_BYTES_MAX {
            self.stopped = true;
            return;
        }
        let data = match fs::metadata(path) {
            Ok(m) if m.is_file() && m.len() <= SEARCH_FILE_MAX => {
                let mut v = Vec::new();
                match File::open(path).and_then(|f| f.take(SEARCH_FILE_MAX).read_to_end(&mut v)) {
                    Ok(_) => v,
                    Err(_) => {
                        self.not_searched += 1;
                        return;
                    }
                }
            }
            _ => {
                self.not_searched += 1;
                return;
            }
        };
        self.read += data.len() as u64;
        let head = &data[..data.len().min(8 * 1024)];
        let Ok(text) = std::str::from_utf8(&data) else {
            self.not_searched += 1;
            return;
        };
        if head.contains(&0) {
            self.not_searched += 1;
            return;
        }
        self.files += 1;
        if text.is_empty() {
            return;
        }
        let rel = find::rel_line(rel);
        // Nothing follows the last line break.
        let text = text.strip_suffix('\n').unwrap_or(text);
        for (i, line) in text.split('\n').enumerate() {
            let line = line.strip_suffix('\r').unwrap_or(line);
            if let Some(d) = definitions {
                let name = self.defines.as_ref().and_then(|n| n.as_deref());
                if !d.in_line(line, name) {
                    continue;
                }
                if self.total >= self.offset && self.lines.len() < find::MAX_PAGE_LINES {
                    self.lines
                        .push(format!("{rel}:{}| {}", i + 1, snippet(line, 0)));
                }
                self.total += 1;
                continue;
            }
            if let Some(re) = &self.re {
                let Some(m) = re.find(line) else {
                    continue;
                };
                if self.total >= self.offset && self.lines.len() < find::MAX_PAGE_LINES {
                    let at = line[..m.start()].chars().count();
                    self.lines
                        .push(format!("{rel}:{}| {}", i + 1, snippet(line, at)));
                }
                self.total += 1;
                continue;
            }
            let chars: Vec<char> = if self.ignore_case {
                crate::paths::fold(line).chars().collect()
            } else {
                line.chars().collect()
            };
            let Some(at) = chars
                .windows(self.want.len())
                .position(|w| w == self.want.as_slice())
            else {
                continue;
            };
            if self.total >= self.offset && self.lines.len() < find::MAX_PAGE_LINES {
                self.lines
                    .push(format!("{rel}:{}| {}", i + 1, snippet(line, at)));
            }
            self.total += 1;
        }
    }
}

/// How [`Inner::relocate`] names what it had to leave behind.
const BOTH_PLACES: &str = "at both places";

/// What follows the reason of a failed move: nothing changed, unless part of
/// the copy is still there.
fn unchanged(reason: &str) -> &'static str {
    if reason.contains(BOTH_PLACES) {
        ""
    } else {
        " Nothing was changed."
    }
}

/// How a search says what it looked for.
struct Wording {
    tool: &'static str,
    /// After "No lines in <path>".
    none: String,
    /// After the number of lines found.
    found: String,
}

/// A matching line, cut to [`MATCH_CHARS`] characters around the match at
/// character `at`.
fn snippet(line: &str, at: usize) -> String {
    let n = line.chars().count();
    if n <= MATCH_CHARS {
        return line.to_string();
    }
    let start = at.saturating_sub(MATCH_CHARS / 3).min(n - MATCH_CHARS);
    let end = start + MATCH_CHARS;
    let mid: String = line.chars().skip(start).take(MATCH_CHARS).collect();
    format!(
        "{}{mid}{}",
        if start > 0 { "…" } else { "" },
        if end < n { "…" } else { "" }
    )
}

/// One entry of a listing, in the listing's order (section 6), which
/// [`entry_order`] gives.
#[derive(PartialEq, Eq)]
struct ListKey {
    /// The name as the system stores it.
    name: std::ffi::OsString,
    path: PathBuf,
}

impl Ord for ListKey {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        entry_order(&self.name, &other.name).then_with(|| self.path.cmp(&other.path))
    }
}

impl PartialOrd for ListKey {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// The line for one entry, and whether its name had to be cut.
fn list_line(key: &ListKey) -> (String, bool) {
    // Shown from the name as the system stores it, so a name that is not
    // valid Unicode is shown as it is (section 7 item 11).
    let raw = key.path.file_name().map(shown_os).unwrap_or_default();
    let (name, cut) = cut_shown_end(&raw, LIST_NAME_CHARS);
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
fn list_head(shown: &str, total: u64, from: u64, count: u64) -> String {
    format!(
        "{shown}: {} entries, sorted by name. This page shows {} of them, from offset {from}.\ntype\tsize\tmodified\tname\n",
        thousands(total),
        thousands(count)
    )
}

/// One page of a listing: the lines for `page`, the entries from `offset` on
/// of the `total` in the folder shown as `shown`, as many as fit.
fn list_page(shown: &str, total: u64, offset: u64, page: &[ListKey]) -> String {
    // The room for the lines: one body, less the longest first line,
    // last line and note this listing can have (every number in them
    // is at most `total + 1`).
    let big = total.saturating_add(1);
    let room = crate::tools::result_body_limit()
        .saturating_sub(chars(&list_head(shown, total, big, big)))
        .saturating_sub(chars(&list_tail(big)) + 1)
        .saturating_sub(chars(LIST_CUT_NOTE) + 1);
    let mut lines = Vec::new();
    let mut used = 0usize;
    let mut cut = false;
    for key in page {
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
    let next = offset.saturating_add(lines.len() as u64);
    let mut out = list_head(shown, total, offset, lines.len() as u64);
    for l in &lines {
        out.push_str(l);
        out.push('\n');
    }
    if cut {
        out.push_str(LIST_CUT_NOTE);
        out.push('\n');
    }
    if next < total {
        out.push_str(&list_tail(next));
    }
    out
}

/// The last line of a listing page that is not the last page.
fn list_tail(next: u64) -> String {
    format!("There are more entries: call fs.list with \"offset\": {next} to see the next ones.")
}

/// Sets a file's modified time from nanoseconds since 1970.
pub(crate) fn set_mtime(p: &Path, ns: i64) -> io::Result<()> {
    let Ok(ns) = u64::try_from(ns) else {
        return Ok(());
    };
    let f = OpenOptions::new().write(true).open(p)?;
    fault::at("ops.mtime", p)
        .and_then(|()| f.set_modified(UNIX_EPOCH + Duration::from_nanos(ns)))?;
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
        by: AllowedBy,
    ) -> Outcome {
        self.allowing = Some(by);
        let o = self.run_allowed(task, r, planned, action);
        self.allowing = None;
        o
    }

    /// Runs the action and keeps the chat's record of the files it showed
    /// or wrote (section 6, "Files that changed since the AI read them").
    fn run_allowed(
        &mut self,
        task: &str,
        r: &Request,
        planned: &Planned,
        action: Action,
    ) -> Outcome {
        let seen = self.seen_before(task, &action);
        self.cur_files.borrow_mut().clear();
        let o = self.run_action(task, r, planned, action);
        let files = std::mem::take(&mut *self.cur_files.borrow_mut());
        if !files.is_empty() && o.status == Status::Ok {
            self.out_files.push((r.id.clone(), files));
            while self.out_files.len() > 16 {
                self.out_files.remove(0);
            }
        }
        if let (Some(seen), Status::Ok) = (seen, o.status) {
            self.seen_after(seen);
        }
        o
    }

    fn run_action(
        &mut self,
        task: &str,
        r: &Request,
        planned: &Planned,
        action: Action,
    ) -> Outcome {
        let summary = planned.summary.as_str();
        let result: OpResult = match action {
            Action::List { path, offset } => self.op_list(&path, offset).map(|b| (b, None)),
            Action::Stat { path } => op_stat(&path).map(|b| (b, None)),
            Action::Read {
                path,
                offset,
                max_bytes,
            } => self
                .op_read(
                    task,
                    &path,
                    offset,
                    max_bytes.min(crate::tools::read_bytes_cap()),
                )
                .map(|b| (b, None)),
            Action::ReadLines { path, line, lines } => self
                .op_read_lines(task, &path, line, lines)
                .map(|b| (b, None)),
            Action::Attach { path } => self.op_attach(task, &path).map(|b| (b, None)),
            Action::Find {
                path,
                pattern,
                depth,
                offset,
                all,
            } => find::op_find(
                &self.data_dir,
                &path,
                &find::Walk {
                    pattern: pattern.as_deref(),
                    depth,
                    all,
                },
                offset,
            )
            .map(|b| (b, None))
            .map_err(Fail::new),
            Action::Search {
                path,
                text,
                pattern,
                ignore_case,
                regex,
                depth,
                offset,
            } => self
                .op_search(
                    task,
                    &path,
                    &text,
                    ignore_case,
                    regex,
                    &find::Walk {
                        pattern: pattern.as_deref(),
                        depth,
                        all: false,
                    },
                    offset,
                )
                .map(|b| (b, None)),
            Action::Outline {
                path,
                name,
                pattern,
                depth,
                offset,
            } => self
                .op_outline(
                    task,
                    &path,
                    name,
                    &find::Walk {
                        pattern: pattern.as_deref(),
                        depth,
                        all: false,
                    },
                    offset,
                )
                .map(|b| (b, None)),
            Action::Mkdir { path, create } => self.op_mkdir(task, r, summary, &path, &create),
            Action::Write {
                path,
                content,
                replace: false,
            } => self.op_write_new(task, r, summary, &path, &content, None),
            Action::Write {
                path,
                content,
                replace: true,
            } => self.op_overwrite(task, r, summary, &path, &content, None),
            Action::Rewrite { files } => self.op_rewrite(task, r, summary, &files),
            Action::ReadMany { paths, max_bytes } => {
                let max_bytes = max_bytes.min(crate::tools::read_bytes_cap());
                Ok((self.op_read_many(task, &paths, max_bytes), None))
            }
            Action::Zip { sources, to } => self.op_zip(task, r, summary, &sources, &to),
            Action::Unzip { zip, to } => self.op_unzip(task, r, summary, &zip, &to),
            Action::NotesRead { file, scope } => {
                self.op_notes_read(task, &file, &scope).map(|b| (b, None))
            }
            Action::ReadTail { path, lines } => {
                self.op_read_tail(task, &path, lines).map(|b| (b, None))
            }
            Action::ReadHex {
                path,
                offset,
                max_bytes,
            } => self
                .op_read_hex(
                    task,
                    &path,
                    offset,
                    max_bytes.min(crate::tools::read_bytes_cap() / 4),
                )
                .map(|b| (b, None)),
            Action::Count {
                path,
                pattern,
                depth,
                all,
            } => self
                .op_count(
                    &path,
                    &find::Walk {
                        pattern: pattern.as_deref(),
                        depth,
                        all,
                    },
                )
                .map(|b| (b, None)),
            Action::Hash { path, sha512 } => self.op_hash(&path, sha512).map(|b| (b, None)),
            Action::Diff {
                path,
                other,
                base,
                offset,
            } => self
                .op_diff(task, &path, other.as_deref(), base.as_ref(), offset)
                .map(|b| (b, None)),
            Action::Git(g) => self.op_git(task, r, summary, g),
            Action::Tree {
                path,
                depth,
                all,
                offset,
            } => find::op_tree(
                &self.data_dir,
                &path,
                &find::Walk {
                    pattern: None,
                    depth,
                    all,
                },
                offset,
            )
            .map(|b| (b, None))
            .map_err(Fail::new),
            Action::Copy { from, to } => self.op_copy(task, r, summary, &from, &to),
            Action::Move {
                from,
                to,
                case_rename,
            } => self.op_move(task, r, summary, &from, &to, case_rename),
            Action::Delete { path } => self.op_delete(task, r, summary, &path, None),
            Action::NotebookRead { path, offset, cell } => self
                .op_notebook_read(task, &path, offset, cell)
                .map(|b| (b, None)),
            Action::Changes { intro, ops } => self.op_changes(task, r, summary, &intro, &ops),
            Action::Run {
                program,
                line,
                cwd,
                args,
            } => self.op_run(task, r, summary, program, line, cwd, args),
            Action::Proc => Err(Fail::new(
                "Nothing was run: this tool is run by Galamay's engine, not here.".into(),
            )),
            Action::External {
                server,
                tool,
                arguments,
            } => self.op_external(task, r, summary, server, tool, arguments),
            Action::Extra {
                tool,
                arguments,
                note,
            } => self.op_extra(task, r, summary, tool, arguments, note),
            Action::Sqlite(s) => self.op_sqlite(task, &s).map(|b| (b, None)),
            Action::ToolsList { server, offset } => Ok((self.tools_list(&server, offset), None)),
            Action::Help { topic } => Ok((
                galamay_protocol::help::help_text_with(topic.as_deref(), &self.extras),
                None,
            )),
        };
        match result {
            Ok((body, step)) => outcome(r, Status::Ok, body, step),
            Err(f) => outcome(r, Status::Error, f.body, f.step),
        }
    }

    // ---- reads -------------------------------------------------------------

    /// Lists one page of a folder (section 6), from the entry at `offset`
    /// in the listing's order. A page holds the entries, in order, that fit
    /// in one result body, so nothing is ever cut; it says the exact offset
    /// of the first entry it does not show. Only the entries up to the end
    /// of the page are kept in memory.
    fn op_list(&self, path: &Path, offset: u64) -> Result<String, Fail> {
        let (shown, _) = cut_shown_end(&display_full(path), LIST_PATH_CHARS);
        let meta = fs::metadata(path)
            .map_err(|e| Fail::new(format!("Could not list {shown}: {}.", io_text(&e))))?;
        if !meta.is_dir() {
            return Err(Fail::new(format!(
                "{shown} is a file, not a folder. Use fs.stat or fs.read for files."
            )));
        }
        let keep = offset.saturating_add(MAX_PAGE_ENTRIES as u64);
        let keep = usize::try_from(keep).unwrap_or(usize::MAX);
        // Keep only the first `keep` names in sort order, so a huge folder
        // never sits in memory.
        let mut heap: BinaryHeap<ListKey> = BinaryHeap::new();
        let mut total: u64 = 0;
        let unlisted =
            |e: io::Error| Fail::new(format!("Could not list {shown}: {}.", io_text(&e)));
        for entry in durable::entries(path).map_err(unlisted)? {
            let entry = entry.map_err(unlisted)?;
            heap.push(ListKey {
                name: entry.file_name(),
                path: entry.path(),
            });
            if heap.len() > keep {
                heap.pop();
            }
            total += 1;
        }
        let sorted = heap.into_sorted_vec();
        if total == 0 {
            return if offset == 0 {
                Ok(format!("{shown} is empty."))
            } else {
                Err(Fail::new(format!(
                    "Offset {offset} is past the end: {shown} is empty."
                )))
            };
        }
        let from = usize::try_from(offset).unwrap_or(usize::MAX);
        // As many names are kept as the page can need, so there are none
        // here only when the offset is past the last one.
        let page = sorted.get(from..).unwrap_or_default();
        if page.is_empty() {
            return Err(Fail::new(format!(
                "Offset {offset} is past the end: {shown} has {} entries, so offsets go from 0 to {}.",
                thousands(total),
                total - 1
            )));
        }
        let out = list_page(&shown, total, offset, page);
        let out = out.trim_end().to_string();
        debug_assert!(chars(&out) <= crate::tools::result_body_limit());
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
        // What the file is comes from its first bytes, not its name.
        match self.sniff_file(&mut f).map_err(fail_io)? {
            Some(Sniffed::Image(kind)) => {
                return self.op_read_image(task, path, f, kind, offset, size);
            }
            Some(Sniffed::Pdf) => {
                return self.op_read_pdf(task, path, f, offset, max_bytes, size);
            }
            _ => {}
        }
        // An offset in a PDF is one in its text, which may be longer.
        if offset > size {
            return Err(Fail::new(format!(
                "Offset {offset} is past the end of {shown}, which has {size} bytes. Offsets go from 0 to {size}."
            )));
        }
        let lead_len = offset.min(3);
        let mut all = Vec::new();
        fault::at("ops.read", path)
            .and_then(|()| f.seek(SeekFrom::Start(offset - lead_len)))
            .and_then(|_| f.take(lead_len + max_bytes).read_to_end(&mut all))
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

    /// Records that content goes to the AI (section 7 item 8) before it
    /// leaves; a failure here returns nothing.
    fn taint_for(&self, task: &str, shown: &str) -> Result<(), Fail> {
        self.db.set_tainted(task).map_err(|e| {
            Fail::new(format!(
                "The content of {shown} was not returned because Galamay could not record that it was read: {e}"
            ))
        })
    }

    /// `fs.read` by lines (section 6): from line `line` (counted from 1), at
    /// most `lines` lines, each shown as its number, `|` and a space, then
    /// the line. Only the returned lines must be valid UTF-8.
    fn op_read_lines(
        &self,
        task: &str,
        path: &Path,
        line: u64,
        lines: u64,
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
        if let Ok(head) = crate::media::head_of(path) {
            if let Some(kind @ (Sniffed::Image(_) | Sniffed::Pdf)) = crate::media::sniff(&head) {
                return Err(Fail::new(format!(
                    "{shown} is {}, not a text file, so it has no lines. Call fs.read with just its path.",
                    if kind == Sniffed::Pdf {
                        "a PDF"
                    } else {
                        "an image"
                    }
                )));
            }
        }
        if meta.len() > READ_LINES_FILE_MAX {
            return Err(Fail::new(format!(
                "{shown} has {}, more than fs.read reads by lines ({}). Read it by bytes with offset instead.",
                bytes(meta.len()),
                bytes(READ_LINES_FILE_MAX)
            )));
        }
        let mut data = Vec::new();
        File::open(path)
            .and_then(|f| f.take(READ_LINES_FILE_MAX + 1).read_to_end(&mut data))
            .map_err(fail_io)?;
        let size = data.len() as u64;
        if data.is_empty() {
            return Ok(format!("{shown} is empty (0 bytes)."));
        }
        let total =
            data.split(|b| *b == b'\n').count() as u64 - u64::from(data.last() == Some(&b'\n'));
        if line > total {
            return Err(Fail::new(format!(
                "Line {line} is past the end: {shown} has {} lines.",
                thousands(total)
            )));
        }
        let mut out = String::new();
        let mut notes: Vec<String> = Vec::new();
        let mut used = 0usize;
        let mut last = line - 1;
        let mut start = 0usize;
        for (i, raw) in data.split(|b| *b == b'\n').enumerate() {
            let n = i as u64 + 1;
            let here = start;
            start += raw.len() + 1;
            if n < line {
                continue;
            }
            if n > total || n >= line + lines {
                break;
            }
            let raw = raw.strip_suffix(b"\r").unwrap_or(raw);
            let text = std::str::from_utf8(raw).map_err(|_| {
                Fail::new(format!(
                    "{shown} is not a UTF-8 text file (line {n} is not valid UTF-8), so its content is not shown. It is a file of {}, modified {}.",
                    bytes(size),
                    utc(meta.modified().ok())
                ))
            })?;
            let (text, cut_at) = match text.char_indices().nth(LINE_CHARS) {
                Some((b, _)) => (&text[..b], Some(here + b)),
                None => (text, None),
            };
            let numbered = format!("{n}| {text}\n");
            let len = chars(&numbered);
            if last >= line
                && used + len > READ_LINES_CHARS.min(crate::tools::result_body_limit() - 1_200)
            {
                break;
            }
            used += len;
            out.push_str(&numbered);
            last = n;
            if let Some(at) = cut_at {
                notes.push(format!(
                    "Line {n} was cut after {} characters; read the rest with fs.read \"offset\": {at}.",
                    thousands(LINE_CHARS as u64)
                ));
            }
        }
        self.taint_for(task, &shown)?;
        let header = if last < total {
            format!(
                "{shown} has {} lines ({}). This is lines {line} to {last}. More remains: call fs.read with \"line\": {}.",
                thousands(total),
                bytes(size),
                last + 1
            )
        } else {
            format!(
                "{shown} has {} lines ({}). This is lines {line} to {last}, the end of the file.",
                thousands(total),
                bytes(size)
            )
        };
        let mut body = format!("{header}\n{out}");
        for n in &notes {
            body.push_str(n);
            body.push('\n');
        }
        let body = body.trim_end_matches('\n').to_string();
        debug_assert!(chars(&body) <= crate::tools::result_body_limit());
        Ok(body)
    }

    /// `fs.search` (section 6): the lines that contain `text` in one file,
    /// or in the files below a folder, a page at a time from `offset`.
    #[allow(clippy::too_many_arguments)]
    fn op_search(
        &self,
        task: &str,
        root: &Path,
        text: &str,
        ignore_case: bool,
        regex: bool,
        w: &find::Walk<'_>,
        offset: u64,
    ) -> Result<String, Fail> {
        let re = if regex {
            Some(crate::tools::build_regex(text, ignore_case, "fs.search").map_err(Fail::new)?)
        } else {
            None
        };
        let want: Vec<char> = if ignore_case {
            crate::paths::fold(text).chars().collect()
        } else {
            text.chars().collect()
        };
        let what = format!(
            "{}\"{}\"{}",
            if regex { "the regular expression " } else { "" },
            quote(text, 64),
            if ignore_case {
                ", letter case ignored"
            } else {
                ""
            }
        );
        let s = Search {
            want,
            re,
            ignore_case,
            defines: None,
            offset,
            total: 0,
            lines: Vec::new(),
            files: 0,
            not_searched: 0,
            read: 0,
            stopped: false,
        };
        self.search_page(
            task,
            root,
            s,
            w,
            &Wording {
                tool: "fs.search",
                none: format!("contain {what}"),
                found: format!("matching lines for {what}"),
            },
        )
    }

    /// `fs.outline` (section 6): the lines that define a function, a type or
    /// a heading in one file, or in the files below a folder; with `name`,
    /// only those that define it.
    fn op_outline(
        &self,
        task: &str,
        root: &Path,
        name: Option<String>,
        w: &find::Walk<'_>,
        offset: u64,
    ) -> Result<String, Fail> {
        let shown = display(root);
        if root.is_file() && crate::outline::for_file(root).is_none() {
            return Err(Fail::new(format!(
                "fs.outline does not know the language of {shown} by its ending. Read it with fs.read, or look for text with fs.search."
            )));
        }
        let wording = match &name {
            Some(n) => Wording {
                tool: "fs.outline",
                none: format!("define \"{}\"", quote(n, 64)),
                found: format!("lines that define \"{}\"", quote(n, 64)),
            },
            None => Wording {
                tool: "fs.outline",
                none: "define a function, a type or a heading that fs.outline knows".into(),
                found: "definitions".into(),
            },
        };
        let s = Search {
            want: Vec::new(),
            re: None,
            ignore_case: false,
            defines: Some(name),
            offset,
            total: 0,
            lines: Vec::new(),
            files: 0,
            not_searched: 0,
            read: 0,
            stopped: false,
        };
        self.search_page(task, root, s, w, &wording)
    }

    /// Runs a search over a file or a folder and gives one page of it.
    fn search_page(
        &self,
        task: &str,
        root: &Path,
        mut s: Search,
        w: &find::Walk<'_>,
        wording: &Wording,
    ) -> Result<String, Fail> {
        let offset = s.offset;
        let shown = display(root);
        let meta = fs::metadata(root)
            .map_err(|e| Fail::new(format!("Could not search {shown}: {}.", io_text(&e))))?;
        let mut notes = if meta.is_dir() {
            let report = find::walk(root, &self.data_dir, w, |f| {
                if f.is_dir || f.is_link || !f.matches {
                    return true;
                }
                s.file(&f.path, &f.rel);
                !s.stopped
            });
            report.notes()
        } else {
            let name = root.file_name().map(shown_os).unwrap_or_default();
            s.file(root, &name);
            Vec::new()
        };
        if s.not_searched > 0 {
            notes.push(format!(
                "{} files were not searched: larger than 4 MiB, binary, or not UTF-8 text.",
                thousands(s.not_searched)
            ));
        }
        if s.stopped {
            notes.push(format!(
                "The search stopped after reading {} files or {}, so some matches may be missing. Search a smaller folder.",
                thousands(SEARCH_FILES_MAX),
                bytes(SEARCH_BYTES_MAX)
            ));
        }
        let named = match w.pattern {
            Some(p) => format!(", in files named \"{}\"", quote(p, 64)),
            None => String::new(),
        };
        let searched = format!("Searched {} files.", thousands(s.files));
        if s.total == 0 {
            let mut out = format!("No lines in {shown} {}{named}. {searched}", wording.none);
            for n in &notes {
                out.push('\n');
                out.push_str(n);
            }
            return Ok(out);
        }
        if offset >= s.total {
            return Err(Fail::new(format!(
                "Offset {offset} is past the end: {} matching lines were found, so offsets go from 0 to {}.",
                thousands(s.total),
                s.total - 1
            )));
        }
        let total = s.total;
        let head_for = |count: u64, at: u64| {
            format!(
                "{shown}: {} {}{named}. {searched} This page shows {} of them, from offset {at}.",
                thousands(total),
                wording.found,
                thousands(count)
            )
        };
        let tail_for = |next: u64| {
            format!(
                "There are more: call {} with \"offset\": {next} to see the next ones.",
                wording.tool
            )
        };
        let big = total.saturating_add(1);
        let room = find::page_room(&head_for(big, big), &tail_for(big), &notes);
        let (page, n) = find::fill_page(&s.lines, room);
        self.taint_for(task, &shown)?;
        let next = offset + n as u64;
        let tail = (next < total).then(|| tail_for(next));
        Ok(find::join_page(
            &head_for(n as u64, offset),
            &page,
            &notes,
            tail.as_deref(),
        ))
    }

    // ---- the journal skeleton ---------------------------------------------

    /// Journals a command and hands it to the engine to start (section 8:
    /// the row stays `pending` until the engine says it started). Taints the
    /// task: a command can bring anything to the AI.
    #[allow(clippy::too_many_arguments)]
    fn op_run(
        &mut self,
        task: &str,
        r: &Request,
        summary: &str,
        program: std::path::PathBuf,
        line: String,
        cwd: std::path::PathBuf,
        args: crate::tools::RunArgs,
    ) -> OpResult {
        let rec = OpRecord::Run {
            program: s(&program),
            args: args.args.clone(),
            line: line.clone(),
            cwd: s(&cwd),
            background: args.background,
            pid: None,
            log: None,
            detached: false,
            end: None,
            class: Some(
                self.class_in(&program, &args.args, r.context.as_ref())
                    .class
                    .as_str()
                    .to_string(),
            ),
        };
        // First, so that a failure leaves no row of a call that never ran.
        self.db.set_tainted(task).map_err(|e| {
            Fail::new(format!(
                "Galamay could not record this command in its journal, so it did not run it. {e}"
            ))
        })?;
        let (_, step) = self.begin(task, r, summary, &rec, None)?;
        let allowed_by = self.allowing.clone().unwrap_or(AllowedBy::User);
        self.run_starts.push(crate::types::RunStart {
            task: task.to_string(),
            call_id: r.id.clone(),
            step,
            program,
            args: args.args,
            line,
            cwd,
            background: args.background,
            wait_secs: args.wait_secs,
            until: args.until,
            stop_at_limit: args.stop_at_limit,
            limit_secs: args.limit_secs,
            input: args.input,
            allowed_by,
        });
        Ok((String::new(), Some(step)))
    }

    #[allow(clippy::too_many_arguments)]
    fn op_external(
        &mut self,
        task: &str,
        r: &Request,
        summary: &str,
        server: String,
        tool: String,
        arguments: serde_json::Value,
    ) -> OpResult {
        let shown = crate::text::cut_middle(&arguments.to_string(), 4_000);
        let rec = OpRecord::External {
            server: server.clone(),
            tool: tool.clone(),
            arguments: shown,
            end: None,
        };
        // First, so that a failure leaves no row of a call that never ran.
        self.db.set_tainted(task).map_err(|e| {
            Fail::new(format!(
                "Galamay could not record this call in its journal, so it did not send it. {e}"
            ))
        })?;
        let (_, step) = self.begin(task, r, summary, &rec, None)?;
        self.external_starts.push(crate::types::ExternalStart {
            task: task.to_string(),
            call_id: r.id.clone(),
            step,
            server,
            tool,
            arguments,
        });
        Ok((String::new(), Some(step)))
    }

    /// The answer of `tools.list`: the server's tools from `offset`, as many
    /// as fit in one result.
    fn tools_list(&self, server: &str, offset: u64) -> String {
        let tools: Vec<&crate::types::ExternalTool> = self
            .external
            .iter()
            .filter(|t| t.server == server)
            .collect();
        let mut out = String::new();
        let start = usize::try_from(offset).unwrap_or(usize::MAX);
        let mut next = None;
        for (i, t) in tools.iter().enumerate().skip(start) {
            let description: String = t
                .description
                .chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect();
            let description = crate::text::cut_middle(description.trim(), 1_000);
            let line = if description.is_empty() {
                format!(
                    "- {}
",
                    t.signature
                )
            } else {
                format!(
                    "- {}: {description}
",
                    t.signature
                )
            };
            if out.len() + line.len() > crate::tools::result_body_limit() - 200 && !out.is_empty() {
                next = Some(i);
                break;
            }
            out.push_str(&line);
        }
        let shown_to = next.unwrap_or(tools.len());
        if start >= tools.len() {
            return format!(
                "{} has {} tools; offset {offset} is past the end.",
                server,
                tools.len()
            );
        }
        out.push_str(&format!(
            "Tools {} to {} of {}.",
            start + 1,
            shown_to,
            tools.len()
        ));
        if let Some(n) = next {
            out.push_str(&format!(" More follow: ask again with \"offset\": {n}."));
        }
        out
    }

    fn begin(
        &mut self,
        task: &str,
        r: &Request,
        summary: &str,
        rec: &OpRecord,
        progress: Option<&Progress>,
    ) -> Result<(i64, u32), Fail> {
        self.record_reversed().map_err(|e| {
            Fail::new(format!(
                "Galamay could not record this change in its journal, so it did not make it. {e}"
            ))
        })?;
        let chat = self
            .chats
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(task)
            .cloned();
        let res = self
            .db
            .insert_pending(NewRow {
                task,
                call_id: &r.id,
                tool: &r.tool,
                summary,
                record: rec,
                progress,
                allowed_by: self.allowing.as_ref(),
                chat: chat.as_ref(),
            })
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
        part_of: Option<u32>,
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
            part_of,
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
        part_of: Option<u32>,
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
        // A test can say that the file changed at one of the two looks.
        let unchanged = || {
            fault::at("ops.stamp", path)
                .and_then(|()| fs::symlink_metadata(path))
                .is_ok_and(|m| stamp(&m) == before)
        };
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
            part_of,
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
        // Looked at before every try: another program can hold the new content
        // for a moment, and the user can save the file in that time.
        let look = || unchanged().then_some(()).ok_or_else(durable::changed_error);
        let swap = || fault::at("ops.replace", path).and_then(|()| fs::rename(&temp, path));
        if let Err(e) = rename_while(cfg!(windows), look, swap) {
            remove_temp(&temp);
            let why = if durable::is_changed(&e) {
                format!(
                    "{shown} changed just before Galamay replaced it. Nothing was changed; try again."
                )
            } else {
                format!(
                    "Could not replace {shown}: {}. Nothing was changed.",
                    io_text(&e)
                )
            };
            return Err(self.fail_row(id, step, &rec, why));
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

    /// `fs.replace` and `fs.edit` with `files`: replaces each file in turn,
    /// one journal row each, the later rows part of the first row's step so
    /// one undo reverses them all. If one fails, those already replaced are
    /// put back at once.
    fn op_rewrite(
        &mut self,
        task: &str,
        r: &Request,
        summary: &str,
        files: &[(PathBuf, String)],
    ) -> OpResult {
        let mut first: Option<u32> = None;
        let mut total = 0u64;
        for (i, (path, content)) in files.iter().enumerate() {
            let part = format!(
                "{} (file {} of {}: {})",
                summary,
                i + 1,
                files.len(),
                display(path)
            );
            match self.op_overwrite(task, r, &part, path, content, first) {
                Ok((_, step)) => {
                    if first.is_none() {
                        first = step;
                    }
                    total += content.len() as u64;
                }
                Err(e) => {
                    let Some(n) = first.filter(|_| i > 0) else {
                        return Err(e);
                    };
                    let back = match self.undo(task, Some(n)) {
                        Ok(rep) if rep.restored as usize == i => format!(
                            " The {i} files changed before it were put back as they were, so nothing was changed."
                        ),
                        Ok(_) | Err(_) => format!(
                            " The {i} files changed before it could not all be put back; they may stay changed. Undo step {n} to try again."
                        ),
                    };
                    return Err(Fail {
                        body: format!("{}{back}", e.body),
                        step: Some(n),
                    });
                }
            }
        }
        Ok((
            format!(
                "Replaced the content of {} files ({} in all). The old content is saved; one undo of this step restores them all.",
                files.len(),
                bytes(total)
            ),
            first,
        ))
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
                        format!("Could not move {fs_} to {ts}: {msg}.{}", unchanged(&msg)),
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

    fn op_delete(
        &mut self,
        task: &str,
        r: &Request,
        summary: &str,
        path: &Path,
        part_of: Option<u32>,
    ) -> OpResult {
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
            part_of,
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
                    format!("Could not delete {shown}: {msg}.{}", unchanged(&msg)),
                ));
            }
        };
        rec = OpRecord::Delete {
            path: s(path),
            trash: s(&dst),
            is_dir,
            fingerprint: hash::fingerprint(&dst, is_dir).ok(),
            part_of,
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
        let (temp, made) = loop {
            let temp = temp_in(parent);
            self.db
                .update(
                    id,
                    status,
                    rec,
                    Some(&Progress::Copying {
                        temp: s(&temp),
                        back: false,
                    }),
                    None,
                )
                .map_err(|e| format!("Galamay could not record progress in its journal ({e})"))?;
            let chunk = || self.cp(Checkpoint::CopyChunk);
            let copied = if is_dir {
                copy_tree_verified(src, &temp, &chunk)
            } else {
                copy_file_verified(src, &temp, true, &chunk)
                    .map(|h| durable::Made::from([(PathBuf::new(), Some(h))]))
            };
            match copied {
                Ok(made) => break (temp, made),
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
        let id_of = |p: &Path| crate::paths::identity(p).ok();
        let copied = Progress::Copied {
            src: id_of(src),
            dst: id_of(dst),
        };
        // With the fingerprint in the journal the step can be undone also when
        // the drive is not there at the start after a crash.
        let known = rec
            .clone()
            .fingerprinted(|| crate::hash::fingerprint(dst, is_dir).ok());
        if let Err(e) = self.db.update(id, status, &known, Some(&copied), None) {
            // The copy is complete and identical; take it back so the journal
            // and the disk agree.
            let _ = durable::take_away(dst, &made);
            return Err(reset(format!(
                "Galamay could not record progress in its journal ({e})"
            )));
        }
        self.cp(Checkpoint::Copied);
        // Remove the original, each file only if it still matches its copy.
        let kept = durable::remove_same(src, dst).unwrap_or_else(|_| vec![src.to_path_buf()]);
        sync_parent(src);
        if kept.is_empty() {
            return Ok(None);
        }
        // Someone already works at the new place: the move stands, and what
        // could not be removed is named.
        if !durable::untouched(dst, &made) {
            return Ok(Some(crate::recovery::left_there(src, dst, &kept)));
        }
        // Put back what was removed and take the copy away, so the original
        // is as it was.
        if let Err(e) = durable::restore_from_copy(src, dst, is_dir, &made) {
            return Ok(Some(format!(
                "The copy is complete, but {} could not be removed from the old place, and putting the rest back failed ({}). The item is now partly at both places.",
                display(&kept[0]),
                io_text(&e)
            )));
        }
        // From here on the original is the whole one, also for a next start.
        let back = Progress::Copying {
            temp: s(&temp),
            back: true,
        };
        let marked = self.db.update(id, status, rec, Some(&back), None).is_ok();
        self.cp(Checkpoint::TakingBack);
        let mut why = format!(
            "{} changed or could not be removed from the old place, so everything was put back as it was",
            display(&kept[0])
        );
        let whole = || Some(dst.to_path_buf());
        let left = if marked {
            durable::take_away(dst, &made).unwrap_or_else(|_| whole())
        } else {
            whole()
        };
        if let Some(p) = left {
            why.push_str(&format!(
                ". {} is {BOTH_PLACES} now: it changed at the new one or could not be removed there",
                display(&p)
            ));
        }
        sync_parent(dst);
        reset_progress();
        Err(why)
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

/// Details of one entry. A missing entry is an answer, not a failure:
/// `exists: no` (section 6).
fn op_stat(path: &Path) -> Result<String, Fail> {
    let shown = display(path);
    let m = match fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Ok(format!("{shown}\nexists: no"));
        }
        Err(e) => {
            return Err(Fail::new(format!(
                "Could not get details of {shown}: {}.",
                io_text(&e)
            )));
        }
    };
    let size = if m.is_file() {
        bytes(m.len())
    } else {
        "-".into()
    };
    Ok(format!(
        "{shown}\nexists: yes\ntype: {}\nsize: {size}\nmodified: {}\nread-only: {}",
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
        let long = "\u{202E}".repeat(5_000);
        let key = ListKey {
            name: long.clone().into(),
            path: PathBuf::from("/no/such/place/for/galamay/tests").join(&long),
        };
        let (line, cut) = list_line(&key);
        assert!(cut);
        assert!(line.starts_with("gone\t-\t-\t\\u{202E}"), "{}", &line[..40]);
        assert!(line.ends_with('…'));
        assert!(!line.contains('\u{202E}'));
        let path = "/".to_string() + &"\u{2066}".repeat(5_000);
        let (shown, _) = crate::text::escape_within(&path, LIST_PATH_CHARS);
        let big = u64::MAX - 1;
        let worst = chars(&list_head(&shown, big, big, big))
            + chars(&list_tail(big))
            + chars(LIST_CUT_NOTE)
            + chars(&line)
            + 3;
        assert!(worst <= RESULT_BODY_CHARS, "{worst}");
        // A name of 255 characters that all need escaping is not cut.
        let name = "\u{202E}".repeat(255);
        let key = ListKey {
            path: PathBuf::from("/no/such/place/for/galamay/tests").join(&name),
            name: name.into(),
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

#[cfg(test)]
mod page_tests {
    use super::*;

    #[test]
    fn a_page_is_cut_only_between_characters_and_bad_bytes_are_refused() {
        for (lead, whole) in [(1, "a"), (2, "é"), (3, "€"), (4, "😀")] {
            assert_eq!(utf8_len(whole.as_bytes()[0]), lead);
        }
        assert_eq!(utf8_len(0xff), 0);
        // Bytes that continue a character which never began.
        assert_eq!(utf8_page(b"a", &[0x80], 1, false), Err(PageError::Invalid));
        assert_eq!(
            utf8_page(&[0x80], &[0x80], 3, false),
            Err(PageError::Invalid)
        );
        // The first of a character longer than the page.
        let euro = "€".as_bytes();
        assert_eq!(
            utf8_page(b"", &euro[..2], 0, true),
            Err(PageError::TooSmall { need: 3 })
        );
        // The file ends inside a character.
        assert_eq!(
            utf8_page(b"", &euro[..2], 0, false),
            Err(PageError::Invalid)
        );
    }
}

/// The refusals an operation meets when the disk changed after it was
/// planned. Each is asked of the operation itself, with no plan before it.
#[cfg(test)]
mod refusal_tests {
    use super::*;
    use crate::NodeOptions;
    use std::io::ErrorKind::StorageFull;

    struct Env {
        d: tempfile::TempDir,
        node: crate::Node,
    }

    impl Env {
        fn new() -> Env {
            Env::with(NodeOptions::default())
        }

        fn with(opts: NodeOptions) -> Env {
            let d = tempfile::tempdir().unwrap();
            let (node, _) = crate::Node::open_with(d.path().join("data"), opts).unwrap();
            Env { d, node }
        }

        fn file(&self, name: &str) -> PathBuf {
            let p = self.d.path().join(name);
            fs::write(&p, "text").unwrap();
            p
        }

        fn folder(&self, name: &str) -> PathBuf {
            let p = self.d.path().join(name);
            fs::create_dir_all(&p).unwrap();
            p
        }

        fn link(&self, name: &str) -> PathBuf {
            let real = self.folder(&format!("{name}-target"));
            let link = self.d.path().join(name);
            crate::test_link::dir_link(&link, &real);
            link
        }
    }

    fn request() -> Request {
        Request::new("c", "fs.write", serde_json::json!({}))
    }

    fn said<T>(r: Result<T, Fail>) -> String {
        match r {
            Ok(_) => panic!("it was not refused"),
            Err(f) => f.body,
        }
    }

    /// A name no system accepts, so that looking at it fails.
    const NO_NAME: &str = "a\0b";

    #[test]
    fn a_folder_that_cannot_be_looked_at_stops_the_change() {
        let why = said(require_folder(Path::new(NO_NAME)));
        assert!(why.starts_with("Could not check the folder "), "{why}");
        let why = said(parent_of(Path::new("")));
        assert!(why.ends_with("has no parent folder."), "{why}");
        let e = Env::new();
        let why = said(e.node.lock().unwrap().op_mkdir(
            "t",
            &request(),
            "s",
            Path::new(NO_NAME),
            &[],
        ));
        assert!(why.starts_with("Could not create "), "{why}");
        let why = said(op_stat(Path::new(NO_NAME)));
        assert!(why.starts_with("Could not get details of "), "{why}");
    }

    #[test]
    fn a_link_is_named_and_never_changed_as_what_it_points_at() {
        let e = Env::new();
        let link = e.link("l");
        let meta = fs::symlink_metadata(&link).unwrap();
        assert_eq!(kind_word(&meta), "link");
        let mut inner = e.node.lock().unwrap();
        for why in [
            said(refuse_link_entry(&meta, "l")),
            said(inner.op_delete("t", &request(), "s", &link, None)),
            said(inner.op_move("t", &request(), "s", &link, &e.d.path().join("to"), false)),
        ] {
            assert!(why.contains("became a link"), "{why}");
        }
        assert!(e.d.path().join("l-target").is_dir());
    }

    #[test]
    fn two_entries_of_one_name_are_ordered_by_their_paths() {
        let key = |path: &str| ListKey {
            name: "n".into(),
            path: path.into(),
        };
        assert!(key("a/n") < key("b/n"));
    }

    #[test]
    fn a_line_cut_for_its_length_is_said_to_be_cut() {
        let long = "n".repeat(LIST_NAME_CHARS + 1);
        let page = [ListKey {
            name: long.clone().into(),
            path: PathBuf::from("/no/such/place").join(&long),
        }];
        let out = list_page("folder", 2, 0, &page);
        assert!(out.contains(LIST_CUT_NOTE), "{out}");
        assert!(out.trim_end().ends_with(&list_tail(1)), "{out}");
    }

    #[test]
    fn what_is_gone_since_the_plan_is_said_and_nothing_is_recorded() {
        let e = Env::new();
        let gone = e.d.path().join("gone");
        let to = e.d.path().join("to");
        let mut inner = e.node.lock().unwrap();
        let empty = Path::new("");
        for (why, start) in [
            (said(inner.op_list(&gone, 0)), "Could not list "),
            (
                said(inner.op_read_lines("t", &gone, 1, 1)),
                "Could not read ",
            ),
            (
                said(inner.op_overwrite("t", &request(), "s", &gone, "x", None)),
                "Could not replace ",
            ),
            (
                said(inner.op_copy("t", &request(), "s", &gone, &to)),
                "Could not copy ",
            ),
            (
                said(inner.op_move("t", &request(), "s", &gone, &to, false)),
                "Could not move ",
            ),
            (
                said(inner.op_delete("t", &request(), "s", &gone, None)),
                "Could not delete ",
            ),
        ] {
            assert!(why.starts_with(start), "{start}: {why}");
        }
        let file = e.file("f");
        let folder = e.folder("d");
        for (why, end) in [
            (
                said(inner.op_overwrite("t", &request(), "s", &folder, "x", None)),
                "is not a file. Nothing was changed.",
            ),
            (
                said(inner.op_copy("t", &request(), "s", &folder, &to)),
                "Nothing was changed.",
            ),
            (
                said(inner.op_write_new("t", &request(), "s", empty, "x", None)),
                "has no parent folder.",
            ),
            (
                said(inner.op_overwrite("t", &request(), "s", empty, "x", None)),
                "has no parent folder.",
            ),
            (
                said(inner.op_copy("t", &request(), "s", &file, empty)),
                "has no parent folder.",
            ),
            (
                said(inner.op_move("t", &request(), "s", &file, empty, false)),
                "has no parent folder.",
            ),
            // The name a path ends with is what goes to the trash.
            (
                said(inner.op_delete("t", &request(), "s", Path::new(".."), None)),
                "cannot be deleted.",
            ),
        ] {
            assert!(why.ends_with(end), "{end}: {why}");
        }
        drop(inner);
        assert!(e.node.tasks().unwrap().is_empty());
        assert_eq!(fs::read_to_string(&file).unwrap(), "text");
        assert!(!to.exists());
    }

    #[test]
    fn a_search_that_cannot_start_is_said() {
        let e = Env::new();
        let inner = e.node.lock().unwrap();
        let everything = find::Walk {
            pattern: None,
            depth: u64::MAX,
            all: true,
        };
        let why = said(inner.op_search("t", e.d.path(), "(", false, true, &everything, 0));
        assert!(why.contains("fs.search"), "{why}");
        let gone = e.d.path().join("gone");
        let why = said(inner.op_search("t", &gone, "x", false, false, &everything, 0));
        assert!(why.starts_with("Could not search "), "{why}");
    }

    #[test]
    fn what_is_no_file_when_it_is_searched_is_counted_as_not_searched() {
        let d = tempfile::tempdir().unwrap();
        let mut search = Search {
            want: vec!['x'],
            re: None,
            ignore_case: false,
            defines: None,
            offset: 0,
            total: 0,
            lines: Vec::new(),
            files: 0,
            not_searched: 0,
            read: 0,
            stopped: false,
        };
        search.file(d.path(), "d");
        assert_eq!((search.not_searched, search.files, search.read), (1, 0, 0));
    }

    #[test]
    fn a_time_or_a_text_that_cannot_be_read_or_set_is_an_error() {
        let e = Env::new();
        let file = e.file("f");
        assert!(set_mtime(&e.d.path().join("gone"), 1).is_err());
        {
            let _no = fault::arm("ops.mtime", e.d.path(), 0, StorageFull);
            assert_eq!(set_mtime(&file, 1).unwrap_err().kind(), StorageFull);
        }
        let inner = e.node.lock().unwrap();
        let _no = fault::arm("ops.read", e.d.path(), 0, StorageFull);
        let why = said(inner.op_read("t", &file, 0, 100));
        assert!(why.starts_with("Could not read "), "{why}");
    }

    #[test]
    fn a_file_that_changes_while_it_is_saved_is_not_replaced() {
        let e = Env::new();
        let file = e.file("f");
        let mut inner = e.node.lock().unwrap();
        let _changed = fault::arm("ops.stamp", e.d.path(), 0, StorageFull);
        let why = said(inner.op_overwrite("t", &request(), "s", &file, "new", None));
        assert!(
            why.contains("changed while Galamay was saving its current content"),
            "{why}"
        );
        drop(inner);
        assert_eq!(fs::read_to_string(&file).unwrap(), "text");
        assert!(e.node.tasks().unwrap().is_empty());
    }

    #[test]
    fn what_cannot_be_put_under_its_name_leaves_nothing() {
        let e = Env::new();
        let file = e.file("f");
        let to = e.d.path().join("to");
        let mut inner = e.node.lock().unwrap();
        let _no = fault::arm("durable.place", e.d.path(), 0, StorageFull);
        for (why, start) in [
            (
                said(inner.op_write_new("t", &request(), "s", &to, "x", None)),
                "Could not write ",
            ),
            (
                said(inner.op_copy("t", &request(), "s", &file, &to)),
                "Could not copy to ",
            ),
        ] {
            assert!(why.starts_with(start), "{why}");
            assert!(why.ends_with("Nothing was changed."), "{why}");
        }
        assert!(!to.exists());
        for entry in fs::read_dir(e.d.path()).unwrap() {
            let name = entry.unwrap().file_name();
            assert!(!name.to_string_lossy().starts_with(durable::TEMP_PREFIX));
        }
    }

    #[test]
    fn a_folder_that_may_be_inside_itself_is_not_moved() {
        let e = Env::new();
        let from = e.folder("from");
        let to = e.d.path().join("to");
        let mut inner = e.node.lock().unwrap();
        crate::paths::test_hook::fail_under(Some(e.d.path().to_path_buf()));
        let why = said(inner.op_move("t", &request(), "s", &from, &to, false));
        crate::paths::test_hook::fail_under(None);
        assert!(why.starts_with("Could not check that "), "{why}");
        assert!(from.is_dir() && !to.exists());
    }

    #[test]
    fn a_move_by_copy_needs_a_folder_above_its_target() {
        let e = Env::with(NodeOptions {
            force_copy_moves: true,
            ..NodeOptions::default()
        });
        let file = e.file("f");
        let record = OpRecord::Note { text: "n".into() };
        let why = e
            .node
            .lock()
            .unwrap()
            .relocate(1, StepStatus::Pending, &record, &file, Path::new(""), false)
            .unwrap_err();
        assert_eq!(why, "the target has no parent folder");
        assert!(file.exists());
    }

    /// A socket is neither a file, a folder nor a link.
    #[cfg(unix)]
    #[test]
    fn what_is_neither_a_file_nor_a_folder_is_not_read_or_copied() {
        let e = Env::new();
        let socket = e.d.path().join("s");
        let _listening = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        assert_eq!(kind_word(&fs::symlink_metadata(&socket).unwrap()), "other");
        let mut inner = e.node.lock().unwrap();
        for why in [
            said(inner.op_read("t", &socket, 0, 10)),
            said(inner.op_read_lines("t", &socket, 1, 1)),
            said(inner.op_copy("t", &request(), "s", &socket, &e.d.path().join("to"))),
        ] {
            assert!(why.ends_with("is not a regular file."), "{why}");
        }
        let walk = find::Walk {
            pattern: None,
            depth: 1,
            all: false,
        };
        let why = said(inner.op_count(&socket, &walk));
        assert!(why.ends_with("is not a file or folder."), "{why}");
    }

    #[test]
    fn a_listing_with_an_entry_that_cannot_be_read_is_refused() {
        let e = Env::new();
        let folder = e.folder("listed");
        fs::write(folder.join("a"), "a").unwrap();
        let _no = crate::fault::arm(
            "durable.entry",
            &folder,
            0,
            std::io::ErrorKind::PermissionDenied,
        );
        let inner = e.node.lock().unwrap();
        let why = said(inner.op_list(&folder, 0));
        assert!(why.starts_with("Could not list "), "{why}");
    }
}
