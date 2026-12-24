//! `fs.find` and the walk `fs.search` shares (section 6): a bounded walk
//! below a folder, in the order of an `fs.list` listing applied name by name
//! from the top, so a folder comes right before what is inside it.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use crate::paths::{display, entry_order, fold, is_within, sensitive_in_names};
use crate::text::{cut_shown_end, quote, shown_os, thousands};
use crate::tools::RESULT_BODY_CHARS;

/// Most entries one walk looks at (fewer in this crate's own unit tests, so
/// that a folder past it is made quickly).
pub(crate) const WALK_LIMIT: usize = if cfg!(test) { 2_000 } else { 100_000 };
/// Folders not looked inside unless the call asks for everything.
const SKIPPED_FOLDERS: &[&str] = &[".git", "node_modules"];
/// Most characters of one relative path in a result.
const PATH_CHARS: usize = 2_048;
/// More lines than any page can hold (the shortest line is 2 characters).
pub(crate) const MAX_PAGE_LINES: usize = RESULT_BODY_CHARS / 2 + 1;

/// What a walk looks at.
pub(crate) struct Walk<'a> {
    /// A name pattern with `*` and `?`, letter case ignored; `None` matches
    /// every name.
    pub pattern: Option<&'a str>,
    /// How many levels down: 1 is the folder's own entries.
    pub depth: u64,
    /// Whether to look inside `.git`, `node_modules` and
    /// `.galamay/worktrees` too.
    pub all: bool,
}

/// One entry a walk reached.
pub(crate) struct Found {
    pub path: PathBuf,
    /// Its path relative to the walked folder, shown with `/` between names
    /// and escapes (section 7 item 11); a folder ends with `/`.
    pub rel: String,
    pub is_dir: bool,
    /// A link (symlink or junction): listed, never followed.
    pub is_link: bool,
    /// Whether its name matches the pattern.
    pub matches: bool,
}

/// What a walk could not do.
#[derive(Default)]
pub(crate) struct WalkReport {
    /// Entries looked at.
    pub entries: usize,
    /// The walk stopped at [`WALK_LIMIT`].
    pub stopped: bool,
    /// Folders that could not be read.
    pub unreadable: usize,
    /// Folders not looked inside because of [`skipped_folder`].
    pub skipped: usize,
    /// Protected entries (section 7 item 4) and Galamay's data folder, left
    /// out entirely.
    pub protected: usize,
}

impl WalkReport {
    /// Plain notes about what the walk left out, one per line.
    pub fn notes(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.stopped {
            out.push(format!(
                "The walk stopped after {} entries, so some may be missing. Look in a smaller folder.",
                thousands(WALK_LIMIT as u64)
            ));
        }
        if self.unreadable > 0 {
            out.push(format!(
                "{} folders could not be read.",
                thousands(self.unreadable as u64)
            ));
        }
        if self.skipped > 0 {
            out.push(format!(
                "Not looked inside {} folders named .git, node_modules or .galamay/worktrees (pass \"all\": true to include them).",
                thousands(self.skipped as u64)
            ));
        }
        if self.protected > 0 {
            out.push(format!(
                "{} protected entries were left out.",
                thousands(self.protected as u64)
            ));
        }
        out
    }
}

/// Whether a walk leaves out what is inside `dir`, named `name`: a
/// [`SKIPPED_FOLDERS`] name, or Galamay's git worktrees, which are copies of
/// the repository around them. A walk that starts inside one is not affected.
fn skipped_folder(dir: &Path, name: &str) -> bool {
    let name = fold(name);
    SKIPPED_FOLDERS.iter().any(|s| name == *s)
        || (name == "worktrees"
            && dir
                .parent()
                .and_then(Path::file_name)
                .is_some_and(|p| fold(&p.to_string_lossy()) == ".galamay"))
}

/// Whether `name` matches `pattern`: `*` stands for any run of characters,
/// `?` for one character, and letter case is ignored.
pub(crate) fn name_matches(pattern: &str, name: &str) -> bool {
    let p: Vec<char> = fold(pattern).chars().collect();
    let n: Vec<char> = fold(name).chars().collect();
    let (mut pi, mut ni) = (0usize, 0usize);
    let mut star: Option<(usize, usize)> = None;
    while ni < n.len() {
        match p.get(pi) {
            Some('*') => {
                star = Some((pi, ni));
                pi += 1;
            }
            Some(c) if *c == '?' || *c == n[ni] => {
                pi += 1;
                ni += 1;
            }
            _ => match star {
                Some((sp, sn)) => {
                    pi = sp + 1;
                    ni = sn + 1;
                    star = Some((sp, sn + 1));
                }
                None => return false,
            },
        }
    }
    p[pi.min(p.len())..].iter().all(|c| *c == '*')
}

struct Pending {
    path: PathBuf,
    rel: String,
    level: u64,
}

/// The entries of `dir`, sorted in listing order. `None` when it cannot be
/// read.
fn sorted_children(dir: &Path) -> Option<Vec<(OsString, PathBuf)>> {
    let mut v: Vec<(OsString, PathBuf)> = fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .map(|e| (e.file_name(), e.path()))
        .collect();
    v.sort_by(|a, b| entry_order(&a.0, &b.0));
    Some(v)
}

fn push_children(
    stack: &mut Vec<Pending>,
    dir: &Path,
    rel: &str,
    level: u64,
    report: &mut WalkReport,
) {
    let Some(children) = sorted_children(dir) else {
        report.unreadable += 1;
        return;
    };
    for (name, path) in children.into_iter().rev() {
        let shown = shown_os(&name);
        stack.push(Pending {
            path,
            rel: format!("{rel}{shown}"),
            level,
        });
    }
}

/// Walks below `root` in listing order and calls `visit` for each entry,
/// until `visit` returns false or the walk is done. Links are listed and not
/// followed; protected entries and Galamay's data folder are left out.
pub(crate) fn walk(
    root: &Path,
    data_dir: &Path,
    w: &Walk<'_>,
    mut visit: impl FnMut(&Found) -> bool,
) -> WalkReport {
    let mut report = WalkReport::default();
    let mut stack: Vec<Pending> = Vec::new();
    push_children(&mut stack, root, "", 1, &mut report);
    while let Some(item) = stack.pop() {
        let name = item
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if sensitive_in_names(std::slice::from_ref(&name)).is_some()
            || is_within(&item.path, data_dir)
        {
            report.protected += 1;
            continue;
        }
        if report.entries >= WALK_LIMIT {
            report.stopped = true;
            break;
        }
        report.entries += 1;
        let meta = fs::symlink_metadata(&item.path).ok();
        let is_link = meta.as_ref().is_some_and(|m| m.file_type().is_symlink());
        let is_dir = !is_link && meta.as_ref().is_some_and(fs::Metadata::is_dir);
        let found = Found {
            rel: if is_dir {
                format!("{}/", item.rel)
            } else {
                item.rel.clone()
            },
            path: item.path.clone(),
            is_dir,
            is_link,
            matches: w.pattern.is_none_or(|p| name_matches(p, &name)),
        };
        if !visit(&found) {
            break;
        }
        if is_dir && item.level < w.depth {
            if !w.all && skipped_folder(&item.path, &name) {
                report.skipped += 1;
                continue;
            }
            push_children(
                &mut stack,
                &item.path,
                &found.rel,
                item.level + 1,
                &mut report,
            );
        }
    }
    report
}

/// A relative path for a result line, cut when it is very long.
pub(crate) fn rel_line(rel: &str) -> String {
    cut_shown_end(rel, PATH_CHARS).0
}

fn chars(s: &str) -> usize {
    s.chars().count()
}

/// Fills one page from `lines` (the lines from `offset` on) and returns it
/// with the number of lines it holds. A page always holds at least one line,
/// so paging never stalls.
pub(crate) fn fill_page(lines: &[String], room: usize) -> (Vec<&String>, usize) {
    let mut page = Vec::new();
    let mut used = 0usize;
    for l in lines {
        let n = chars(l) + 1;
        if !page.is_empty() && used + n > room {
            break;
        }
        used += n;
        page.push(l);
    }
    let n = page.len();
    (page, n)
}

/// The room for the lines of a page: a result body less its first line, its
/// last line and its notes.
pub(crate) fn page_room(head: &str, tail: &str, notes: &[String]) -> usize {
    let notes: usize = notes.iter().map(|n| chars(n) + 1).sum();
    crate::tools::result_body_limit()
        .saturating_sub(chars(head) + 1)
        .saturating_sub(chars(tail) + 1)
        .saturating_sub(notes)
}

/// Joins a page: its first line, its lines, its notes and its last line.
pub(crate) fn join_page(
    head: &str,
    page: &[&String],
    notes: &[String],
    tail: Option<&str>,
) -> String {
    let mut out = String::new();
    out.push_str(head);
    out.push('\n');
    for l in page {
        out.push_str(l);
        out.push('\n');
    }
    for n in notes {
        out.push_str(n);
        out.push('\n');
    }
    if let Some(t) = tail {
        out.push_str(t);
    }
    out.trim_end().to_string()
}

/// `fs.find` (section 6): the entries below `root` whose name matches, a
/// page at a time from `offset`.
pub(crate) fn op_find(
    data_dir: &Path,
    root: &Path,
    w: &Walk<'_>,
    offset: u64,
) -> Result<String, String> {
    let shown = display(root);
    match fs::metadata(root) {
        Ok(m) if m.is_dir() => {}
        Ok(_) => {
            return Err(format!(
                "{shown} is a file, not a folder. Use fs.stat or fs.search for one file."
            ));
        }
        Err(e) => {
            return Err(format!(
                "Could not look in {shown}: {}.",
                crate::text::io_text(&e)
            ));
        }
    }
    let from = usize::try_from(offset).unwrap_or(usize::MAX);
    let mut total: u64 = 0;
    let mut lines: Vec<String> = Vec::new();
    let report = walk(root, data_dir, w, |f| {
        if f.matches {
            if total >= offset && lines.len() < MAX_PAGE_LINES {
                let link = if f.is_link { " (link)" } else { "" };
                lines.push(format!("{}{link}", rel_line(&f.rel)));
            }
            total += 1;
        }
        true
    });
    let what = match w.pattern {
        Some(p) => format!(" named \"{}\"", quote(p, 64)),
        None => String::new(),
    };
    let notes = report.notes();
    if total == 0 {
        let mut out = format!(
            "No entries{what} were found in {shown}, at most {} levels down.",
            w.depth
        );
        for n in &notes {
            out.push('\n');
            out.push_str(n);
        }
        return Ok(out);
    }
    if offset >= total {
        return Err(format!(
            "Offset {offset} is past the end: {} entries{what} were found, so offsets go from 0 to {}.",
            thousands(total),
            total - 1
        ));
    }
    let big = total.saturating_add(1);
    let head_for = |count: u64, at: u64| {
        format!(
            "{shown}: {} entries{what}, at most {} levels down, in listing order. This page shows {} of them, from offset {at}.",
            thousands(total),
            w.depth,
            thousands(count)
        )
    };
    let tail_for = |next: u64| {
        format!("There are more: call fs.find with \"offset\": {next} to see the next ones.")
    };
    let room = page_room(&head_for(big, big), &tail_for(big), &notes);
    let (page, n) = fill_page(&lines, room);
    let next = from as u64 + n as u64;
    let tail = (next < total).then(|| tail_for(next));
    Ok(join_page(
        &head_for(n as u64, offset),
        &page,
        &notes,
        tail.as_deref(),
    ))
}

/// `fs.tree` (section 6): the folder `root` as an indented tree, a page
/// at a time from `offset`. Folders end with `/`, files show their size.
pub(crate) fn op_tree(
    data_dir: &Path,
    root: &Path,
    w: &Walk<'_>,
    offset: u64,
) -> Result<String, String> {
    let shown = display(root);
    match fs::metadata(root) {
        Ok(m) if m.is_dir() => {}
        Ok(_) => {
            return Err(format!(
                "{shown} is a file, not a folder. Use fs.stat for one file."
            ));
        }
        Err(e) => {
            return Err(format!(
                "Could not look in {shown}: {}.",
                crate::text::io_text(&e)
            ));
        }
    }
    let mut total: u64 = 0;
    let mut lines: Vec<String> = Vec::new();
    let report = walk(root, data_dir, w, |f| {
        if total >= offset && lines.len() < MAX_PAGE_LINES {
            let rel = f.rel.trim_end_matches('/');
            let level = rel.matches('/').count();
            let name = rel.rsplit('/').next().unwrap_or(rel);
            let what = if f.is_link {
                " (link)".to_string()
            } else if f.is_dir {
                "/".to_string()
            } else {
                // Nothing is said of a file that is gone meanwhile.
                fs::symlink_metadata(&f.path)
                    .map(|m| format!(" ({})", crate::text::bytes(m.len())))
                    .unwrap_or_default()
            };
            lines.push(format!(
                "{}{}{what}",
                "  ".repeat(level),
                cut_shown_end(name, PATH_CHARS).0
            ));
        }
        total += 1;
        true
    });
    let notes = report.notes();
    if total == 0 {
        let mut out = format!("{shown} is empty.");
        for n in &notes {
            out.push('\n');
            out.push_str(n);
        }
        return Ok(out);
    }
    if offset >= total {
        return Err(format!(
            "Offset {offset} is past the end: the tree has {} entries, so offsets go from 0 to {}.",
            thousands(total),
            total - 1
        ));
    }
    let big = total.saturating_add(1);
    let head_for = |count: u64, at: u64| {
        format!(
            "{shown}: {} entries, at most {} levels down, in listing order. This page shows {} of them, from offset {at}.",
            thousands(total),
            w.depth,
            thousands(count)
        )
    };
    let tail_for = |next: u64| {
        format!("There are more: call fs.tree with \"offset\": {next} to see the next ones.")
    };
    let room = page_room(&head_for(big, big), &tail_for(big), &notes);
    let (page, n) = fill_page(&lines, room);
    let next = offset + n as u64;
    let tail = (next < total).then(|| tail_for(next));
    Ok(join_page(
        &head_for(n as u64, offset),
        &page,
        &notes,
        tail.as_deref(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_match_names_without_regard_to_case() {
        assert!(name_matches("*.rs", "main.RS"));
        assert!(name_matches("m?in.*", "main.rs"));
        assert!(name_matches("*", ""));
        assert!(name_matches("a*b*c", "aXXbYYc"));
        assert!(!name_matches("a*b*c", "aXXbYY"));
        assert!(!name_matches("?", ""));
        assert!(!name_matches("*.rs", "main.rs.bak"));
    }

    #[test]
    fn a_walk_that_stops_early_says_that_entries_may_be_missing() {
        let d = tempfile::tempdir().unwrap();
        let everything = Walk {
            pattern: None,
            depth: 2,
            all: false,
        };
        let mut seen = 0;
        let mut look = |_: &Found| {
            seen += 1;
            true
        };
        for i in 0..WALK_LIMIT {
            std::fs::create_dir(d.path().join(format!("f{i}"))).unwrap();
        }
        let data = d.path().join("no-data-folder");
        let whole = walk(d.path(), &data, &everything, &mut look);
        assert!(!whole.stopped && whole.notes().is_empty());
        std::fs::create_dir(d.path().join("f0/more")).unwrap();
        let cut = walk(d.path(), &data, &everything, &mut look);
        assert!(cut.stopped);
        assert_eq!(seen, 2 * WALK_LIMIT);
        let notes = cut.notes();
        assert!(
            notes[0].contains("stopped after 2,000 entries"),
            "{notes:?}"
        );
    }
}
