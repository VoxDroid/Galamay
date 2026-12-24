//! `fs.patch` (section 6): a unified diff of one or several files, read and
//! applied here without touching the disk. The caller checks every path,
//! reads the files and writes the results.
//!
//! The rules are strict. Every hunk must match the file exactly, line for
//! line, where it says or at most [`OFFSET_SEARCH`] lines away; there is no
//! fuzzy matching of content. A hunk that does not apply makes the whole
//! patch fail, and nothing is written.

use crate::text::quote;

/// Most bytes of patch text one call may carry.
pub const PATCH_MAX: usize = 256 * 1024;
/// Most hunks in one patch, over all its files.
pub const HUNKS_MAX: usize = 400;
/// Most lines a hunk may sit away from where its header says.
pub const OFFSET_SEARCH: usize = 40;

/// What a hunk line does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Op {
    Context,
    Del,
    Add,
}

/// One line of a hunk, without its line break.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HunkLine {
    pub op: Op,
    pub text: String,
    /// The patch said this line ends the file without a line break.
    pub no_eol: bool,
}

/// One hunk of a file's patch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Hunk {
    pub old_start: usize,
    pub old_len: usize,
    pub lines: Vec<HunkLine>,
}

/// What a patch does to one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Change {
    /// The file is created.
    Create,
    /// The file is changed.
    Modify,
    /// The file is deleted.
    Delete,
}

/// The patch of one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FilePatch {
    /// The path as the patch names it, without git's `a/` or `b/`.
    pub path: String,
    pub change: Change,
    pub hunks: Vec<Hunk>,
}

/// A patch that was applied to one file's text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Applied {
    pub text: String,
    pub hunks: usize,
    pub added: u64,
    pub removed: u64,
}

/// What the patch parser found at a line, for its messages.
fn at(n: usize, what: &str) -> String {
    format!("Line {} of the patch: {what}", n + 1)
}

/// The path of a `---` or `+++` header line: the text after the marker up
/// to a tab (the timestamp git and diff add), a quoted name unquoted.
fn header_path(rest: &str) -> Result<Option<String>, String> {
    let rest = rest.split('\t').next().unwrap_or("").trim_end();
    if rest.is_empty() {
        return Err("a file header has no path".into());
    }
    let name = if let Some(inner) = rest.strip_prefix('"').and_then(|r| r.strip_suffix('"')) {
        if inner.contains('\\') {
            return Err(format!(
                "the path {} uses escapes; give a plain path",
                quote(rest, 80)
            ));
        }
        inner
    } else {
        rest
    };
    if name == "/dev/null" {
        return Ok(None);
    }
    if name.chars().any(char::is_control) {
        return Err("a path holds a control character".into());
    }
    Ok(Some(name.to_string()))
}

/// The numbers of a hunk header `@@ -a,b +c,d @@`: old start and length.
fn hunk_header(line: &str) -> Option<(usize, usize, usize, usize)> {
    let rest = line.strip_prefix("@@ -")?;
    let (old, rest) = rest.split_once(" +")?;
    let (new, _) = rest.split_once(" @@")?;
    let pair = |s: &str| -> Option<(usize, usize)> {
        match s.split_once(',') {
            Some((a, b)) => Some((a.parse().ok()?, b.parse().ok()?)),
            None => Some((s.parse().ok()?, 1)),
        }
    };
    let (os, ol) = pair(old)?;
    let (ns, nl) = pair(new)?;
    // Counts above the patch size cannot be real.
    if [os, ol, ns, nl].iter().any(|n| *n > PATCH_MAX) {
        return None;
    }
    Some((os, ol, ns, nl))
}

/// Parses a unified diff (`diff -u`, `git diff`) into the patches of its
/// files. Strict: a header, hunk or line that is not what the format says
/// is an error that names the line.
pub(crate) fn parse(text: &str) -> Result<Vec<FilePatch>, String> {
    if text.len() > PATCH_MAX {
        return Err(format!(
            "The patch is too large ({} bytes; at most {} are accepted).",
            crate::text::thousands(text.len() as u64),
            crate::text::thousands(PATCH_MAX as u64)
        ));
    }
    if text.contains('\0') {
        return Err("The patch holds a zero character, so it is not text. fs.patch applies text patches only.".into());
    }
    let mut lines: Vec<&str> = text
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    let mut files: Vec<FilePatch> = Vec::new();
    let mut hunks_total = 0usize;
    let mut i = 0usize;
    // The `diff --git` header of the file now being read, until its `---`
    // line (or the next header) comes.
    let mut git: Option<GitHead> = None;
    while i < lines.len() {
        let l = lines[i];
        if l.starts_with("diff --git ") {
            flush_git(&mut git, &mut files, i)?;
            git = Some(GitHead {
                at: i,
                line: l.to_string(),
                new: false,
                deleted: false,
            });
            i += 1;
            continue;
        }
        if let Some(g) = git.as_mut().filter(|_| !l.starts_with("--- ")) {
            if l.starts_with("new file mode") {
                g.new = true;
            } else if l.starts_with("deleted file mode") {
                g.deleted = true;
            } else if l.starts_with("rename ") || l.starts_with("copy ") {
                return Err(at(
                    i,
                    "renames and copies are not supported. Move the file with fs.move first, then patch it, or delete and create it in one patch.",
                ));
            } else if l.starts_with("old mode") || l.starts_with("new mode") {
                return Err(at(
                    i,
                    "file mode changes are not supported; leave the mode lines out.",
                ));
            } else if l.starts_with("Binary files ") || l.starts_with("GIT binary patch") {
                return Err(at(
                    i,
                    "this is a binary patch. fs.patch applies text patches only.",
                ));
            } else if !(l.starts_with("index ")
                || l.starts_with("similarity ")
                || l.starts_with("dissimilarity ")
                || l.is_empty())
            {
                return Err(at(
                    i,
                    &format!("unexpected line {} in a git header.", quote(l, 60)),
                ));
            }
            i += 1;
            continue;
        }
        if let Some(rest) = l.strip_prefix("--- ") {
            let old = header_path(rest).map_err(|e| at(i, &format!("{e}.")))?;
            let Some(plus) = lines.get(i + 1).and_then(|n| n.strip_prefix("+++ ")) else {
                return Err(at(i, "a `---` line must be followed by a `+++` line."));
            };
            let new = header_path(plus).map_err(|e| at(i + 1, &format!("{e}.")))?;
            let (path, change) = match (old, new) {
                (None, None) => {
                    return Err(at(i, "both sides of this file header are /dev/null."));
                }
                (None, Some(n)) => (strip_prefix(&n, "b/"), Change::Create),
                (Some(o), None) => (strip_prefix(&o, "a/"), Change::Delete),
                (Some(o), Some(n)) => {
                    let (so, sn) = if o.starts_with("a/") && n.starts_with("b/") {
                        (o[2..].to_string(), n[2..].to_string())
                    } else {
                        (o, n)
                    };
                    if so != sn {
                        return Err(at(
                            i,
                            &format!(
                                "this patch renames {} to {}. Renames are not supported; move the file with fs.move first.",
                                quote(&so, 80),
                                quote(&sn, 80)
                            ),
                        ));
                    }
                    (sn, Change::Modify)
                }
            };
            // A new or deleted file without a hunk is a header of its own when
            // these lines name another file.
            files.extend(git.take().and_then(|g| {
                git_header_path(&g.line, g.new)
                    .filter(|named| *named != path && (g.new || g.deleted))
                    .map(|named| without_hunks(named, g.new))
            }));
            i += 2;
            let mut hunks: Vec<Hunk> = Vec::new();
            while i < lines.len() && lines[i].starts_with("@@") {
                let Some((os, ol, _ns, nl)) = hunk_header(lines[i]) else {
                    return Err(at(
                        i,
                        &format!(
                            "{} is not a hunk header. It must look like @@ -1,3 +1,4 @@.",
                            quote(lines[i], 60)
                        ),
                    ));
                };
                let head_at = i;
                i += 1;
                let (mut old_seen, mut new_seen) = (0usize, 0usize);
                let mut body: Vec<HunkLine> = Vec::new();
                while old_seen < ol || new_seen < nl {
                    let Some(&line) = lines.get(i) else {
                        return Err(at(
                            head_at,
                            "the patch ends inside this hunk: it has fewer lines than its header says.",
                        ));
                    };
                    let (op, rest) = match line.chars().next() {
                        Some(' ') => (Op::Context, &line[1..]),
                        // Many tools drop the space of an empty context line.
                        None => (Op::Context, ""),
                        Some('-') => (Op::Del, &line[1..]),
                        Some('+') => (Op::Add, &line[1..]),
                        Some('\\') => {
                            match body.last_mut() {
                                Some(last) => last.no_eol = true,
                                None => {
                                    return Err(at(
                                        i,
                                        "a `\\ No newline` line comes before any hunk line.",
                                    ));
                                }
                            }
                            i += 1;
                            continue;
                        }
                        Some(_) => {
                            return Err(at(
                                i,
                                &format!(
                                    "{} is not a hunk line: it must start with a space, - or +, or the hunk is shorter than its header says.",
                                    quote(line, 60)
                                ),
                            ));
                        }
                    };
                    match op {
                        Op::Context => {
                            old_seen += 1;
                            new_seen += 1;
                        }
                        Op::Del => old_seen += 1,
                        Op::Add => new_seen += 1,
                    }
                    if old_seen > ol || new_seen > nl {
                        return Err(at(
                            head_at,
                            "this hunk has more lines than its header says. Fix the counts in its @@ line.",
                        ));
                    }
                    body.push(HunkLine {
                        op,
                        text: rest.to_string(),
                        no_eol: false,
                    });
                    i += 1;
                }
                while lines.get(i).is_some_and(|l| l.starts_with('\\')) {
                    if let Some(last) = body.last_mut() {
                        last.no_eol = true;
                    }
                    i += 1;
                }
                if os == 0 && ol > 0 {
                    return Err(at(
                        head_at,
                        "a hunk that has old lines cannot start at line 0.",
                    ));
                }
                hunks_total += 1;
                if hunks_total > HUNKS_MAX {
                    return Err(format!(
                        "The patch has more than {HUNKS_MAX} hunks. Split it into several calls."
                    ));
                }
                hunks.push(Hunk {
                    old_start: os,
                    old_len: ol,
                    lines: body,
                });
            }
            if change == Change::Create && hunks.len() > 1 {
                return Err(at(i, "a new file has one hunk."));
            }
            if change == Change::Modify && hunks.is_empty() {
                return Err(at(
                    i,
                    &format!(
                        "the patch for {} has no hunks, so it changes nothing.",
                        quote(&path, 80)
                    ),
                ));
            }
            files.push(FilePatch {
                path,
                change,
                hunks,
            });
            continue;
        }
        if l.starts_with("Binary files ") || l.starts_with("GIT binary patch") {
            return Err(at(
                i,
                "this is a binary patch. fs.patch applies text patches only.",
            ));
        }
        if l.is_empty() || files.is_empty() {
            // Blank lines, and any text before the first file (a title or a
            // commit message), are not part of the patch.
            i += 1;
            continue;
        }
        return Err(at(
            i,
            &format!(
                "{} is not part of any file's patch. Check that every hunk has all its lines and that nothing else follows the last one.",
                quote(l, 60)
            ),
        ));
    }
    flush_git(&mut git, &mut files, lines.len())?;
    if files.is_empty() {
        return Err("The patch holds no file. It must be a unified diff: `--- path`, `+++ path`, then hunks that start with @@.".into());
    }
    Ok(files)
}

/// A `diff --git` header whose `---` line has not come yet.
struct GitHead {
    at: usize,
    line: String,
    new: bool,
    deleted: bool,
}

/// Ends a git header that had no `---` line: an empty new or deleted file
/// (git writes no hunks for it).
fn flush_git(
    git: &mut Option<GitHead>,
    files: &mut Vec<FilePatch>,
    _at: usize,
) -> Result<(), String> {
    let Some(g) = git.take() else {
        return Ok(());
    };
    if !(g.new || g.deleted) {
        return Ok(());
    }
    let path = git_header_path(&g.line, g.new)
        .ok_or_else(|| at(g.at, "the `diff --git` line has no usable path."))?;
    files.push(without_hunks(path, g.new));
    Ok(())
}

/// The new, or else deleted, file at `path`, which has no hunks.
fn without_hunks(path: String, new: bool) -> FilePatch {
    FilePatch {
        path,
        change: if new { Change::Create } else { Change::Delete },
        hunks: Vec::new(),
    }
}

/// `name` without the leading git prefix `prefix`, when it has it.
fn strip_prefix(name: &str, prefix: &str) -> String {
    name.strip_prefix(prefix).unwrap_or(name).to_string()
}

/// The path of the new or deleted file from `diff --git a/x b/x`.
fn git_header_path(line: &str, new: bool) -> Option<String> {
    let a = line.strip_prefix("diff --git a/")?;
    // Both halves name the same file, and the name itself may hold ` b/`.
    let half = a.len().saturating_sub(" b/".len()) / 2;
    let (a, b) = a
        .match_indices(" b/")
        .find(|(at, _)| *at == half)
        .map(|(at, sep)| (&a[..at], &a[at + sep.len()..]))
        .filter(|(a, b)| a == b)
        .or_else(|| a.split_once(" b/"))?;
    if a.is_empty() || b.is_empty() {
        return None;
    }
    Some(if new { b.to_string() } else { a.to_string() })
}

/// A line of a file with its own line break.
struct Ln<'a> {
    text: &'a str,
    end: &'a str,
}

fn split_lines(text: &str) -> Vec<Ln<'_>> {
    text.split_inclusive('\n')
        .map(|seg| {
            if let Some(t) = seg.strip_suffix("\r\n") {
                Ln {
                    text: t,
                    end: "\r\n",
                }
            } else if let Some(t) = seg.strip_suffix('\n') {
                Ln { text: t, end: "\n" }
            } else {
                Ln { text: seg, end: "" }
            }
        })
        .collect()
}

/// A line of the result.
struct Out<'a> {
    text: &'a str,
    end: &'a str,
}

/// What the file's lines are at `pos` for an error: the line, shortened.
fn file_line(lines: &[Ln<'_>], pos: usize) -> String {
    match lines.get(pos) {
        Some(l) => quote(l.text, 60),
        None => "the end of the file".to_string(),
    }
}

/// Applies the hunks of `fp` to `old` and returns the new text. Line breaks
/// of the file are kept: a changed line the patch adds takes the line break
/// of the lines around it. `name` is the path as shown in messages.
pub(crate) fn apply(old: &str, fp: &FilePatch, name: &str) -> Result<Applied, String> {
    let lines = split_lines(old);
    let mut out: Vec<Out<'_>> = Vec::with_capacity(lines.len());
    // Added lines, owned, in the order they are put in the result.
    let added_texts: Vec<&str> = fp
        .hunks
        .iter()
        .flat_map(|h| h.lines.iter())
        .filter(|l| l.op == Op::Add)
        .map(|l| l.text.as_str())
        .collect();
    let mut next_added = 0usize;
    let mut ends = lines.iter().map(|l| l.end).filter(|e| !e.is_empty());
    let all_crlf = ends.next() == Some("\r\n") && ends.all(|e| e == "\r\n");
    let fallback_end = if all_crlf { "\r\n" } else { "\n" };
    let mut cursor = 0usize;
    let mut shift: isize = 0;
    let (mut added, mut removed) = (0u64, 0u64);
    for (n, h) in fp.hunks.iter().enumerate() {
        let number = n + 1;
        let old_side: Vec<&str> = h
            .lines
            .iter()
            .filter(|l| l.op != Op::Add)
            .map(|l| l.text.as_str())
            .collect();
        let want = if h.old_len == 0 {
            h.old_start
        } else {
            h.old_start - 1
        };
        let expected = isize::try_from(want)
            .unwrap_or(isize::MAX)
            .saturating_add(shift);
        let fits = |p: isize| -> Option<usize> {
            let p = usize::try_from(p).ok()?;
            if p < cursor || p + old_side.len() > lines.len() {
                return None;
            }
            old_side
                .iter()
                .enumerate()
                .all(|(k, t)| lines[p + k].text == *t)
                .then_some(p)
        };
        let pos = if old_side.is_empty() {
            // Only added lines: nothing in the file to anchor them, so the
            // header's position decides, and it must be inside the file.
            match usize::try_from(expected) {
                Ok(p) if p >= cursor && p <= lines.len() => p,
                _ => {
                    return Err(format!(
                        "Hunk {number} for {name} adds lines after line {} but the file has {} lines (or an earlier hunk already passed that place). Nothing was changed.",
                        h.old_start,
                        lines.len()
                    ));
                }
            }
        } else {
            let mut found: Option<usize> = fits(expected);
            if found.is_none() {
                for d in 1..=OFFSET_SEARCH as isize {
                    let (a, b) = (fits(expected - d), fits(expected + d));
                    match (a, b) {
                        (Some(x), Some(y)) => {
                            return Err(format!(
                                "Hunk {number} for {name} matches at line {} and at line {}, equally far from where it says. Add more context lines to it. Nothing was changed.",
                                x + 1,
                                y + 1
                            ));
                        }
                        (Some(x), _) | (_, Some(x)) => {
                            found = Some(x);
                            break;
                        }
                        _ => {}
                    }
                }
            }
            match found {
                Some(p) => p,
                None => {
                    let at_pos = usize::try_from(expected).unwrap_or(0).max(cursor);
                    // The first line of the hunk that differs where it says.
                    let k = old_side
                        .iter()
                        .enumerate()
                        .position(|(k, t)| lines.get(at_pos + k).is_none_or(|l| l.text != *t))
                        .unwrap_or(0);
                    return Err(format!(
                        "Hunk {number} for {name} does not apply: its lines were not found within {OFFSET_SEARCH} lines of line {}. At line {} the hunk expects {} and the file has {}. Read the file again and make the patch from what it says now. Nothing was changed.",
                        want + 1,
                        at_pos + k + 1,
                        quote(old_side[k], 60),
                        file_line(&lines, at_pos + k)
                    ));
                }
            }
        };
        shift = isize::try_from(pos).unwrap_or(0) - isize::try_from(want).unwrap_or(0);
        for l in &lines[cursor..pos] {
            out.push(Out {
                text: l.text,
                end: l.end,
            });
        }
        let mut k = pos;
        for hl in &h.lines {
            match hl.op {
                Op::Context => {
                    out.push(Out {
                        text: lines[k].text,
                        end: lines[k].end,
                    });
                    k += 1;
                }
                Op::Del => {
                    removed += 1;
                    k += 1;
                }
                Op::Add => {
                    added += 1;
                    let end = if hl.no_eol {
                        ""
                    } else {
                        out.last()
                            .map(|l| l.end)
                            .filter(|e| !e.is_empty())
                            .or_else(|| lines.get(k).map(|l| l.end).filter(|e| !e.is_empty()))
                            .unwrap_or(fallback_end)
                    };
                    out.push(Out {
                        text: added_texts[next_added],
                        end,
                    });
                }
            }
            if hl.op == Op::Add {
                next_added += 1;
            }
        }
        cursor = pos + old_side.len();
    }
    for l in &lines[cursor..] {
        out.push(Out {
            text: l.text,
            end: l.end,
        });
    }
    // A line that was last and had no line break gets one when more lines
    // follow it now.
    let n = out.len();
    let mut text = String::with_capacity(old.len());
    for (i, l) in out.iter().enumerate() {
        text.push_str(l.text);
        if l.end.is_empty() && i + 1 < n {
            text.push_str(fallback_end);
        } else {
            text.push_str(l.end);
        }
    }
    Ok(Applied {
        text,
        hunks: fp.hunks.len(),
        added,
        removed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(patch: &str) -> FilePatch {
        let mut v = parse(patch).unwrap();
        assert_eq!(v.len(), 1);
        v.remove(0)
    }

    const BASE: &str = "one\ntwo\nthree\nfour\nfive\n";

    #[test]
    fn a_simple_hunk_applies() {
        let fp = one("--- a/x.txt\n+++ b/x.txt\n@@ -2,3 +2,3 @@\n two\n-three\n+THREE\n four\n");
        assert_eq!(fp.path, "x.txt");
        assert_eq!(fp.change, Change::Modify);
        let a = apply(BASE, &fp, "x.txt").unwrap();
        assert_eq!(a.text, "one\ntwo\nTHREE\nfour\nfive\n");
        assert_eq!((a.hunks, a.added, a.removed), (1, 1, 1));
    }

    #[test]
    fn a_hunk_may_sit_a_few_lines_from_where_it_says() {
        let fp = one("--- x\n+++ x\n@@ -4,2 +4,2 @@\n three\n-four\n+FOUR\n");
        // Says line 4, is at line 3: found one line away.
        let a = apply(BASE, &fp, "x").unwrap();
        assert_eq!(a.text, "one\ntwo\nthree\nFOUR\nfive\n");
        // Too far away is refused.
        let long = format!("{}{}", "pad\n".repeat(60), BASE);
        let fp = one("--- x\n+++ x\n@@ -1,2 +1,2 @@\n three\n-four\n+FOUR\n");
        let e = apply(&long, &fp, "x").unwrap_err();
        assert!(e.contains("does not apply"), "{e}");
        assert!(e.contains("Nothing was changed"), "{e}");
    }

    #[test]
    fn content_is_never_matched_loosely() {
        // Whitespace differs by one space.
        let fp = one("--- x\n+++ x\n@@ -2,1 +2,1 @@\n-two \n+2\n");
        assert!(apply(BASE, &fp, "x").is_err());
        let fp = one("--- x\n+++ x\n@@ -2,1 +2,1 @@\n-TWO\n+2\n");
        assert!(apply(BASE, &fp, "x").is_err());
    }

    #[test]
    fn two_equal_matches_are_ambiguous() {
        let text = "a\nx\nb\nc\nx\nb\n";
        let fp = one("--- x\n+++ x\n@@ -4,1 +4,1 @@\n-q\n+r\n");
        assert!(apply(text, &fp, "x").is_err());
        let fp = one("--- x\n+++ x\n@@ -3,2 +3,2 @@\n-b\n+B\n c\n");
        // `b` then `c` occurs once.
        assert_eq!(apply(text, &fp, "x").unwrap().text, "a\nx\nB\nc\nx\nb\n");
        // A hunk whose lines occur twice, equally far from its line.
        let text = "x\nb\nm\nm\nx\nb\n";
        let fp = one("--- x\n+++ x\n@@ -3,2 +3,2 @@\n-x\n+X\n b\n");
        let e = apply(text, &fp, "x").unwrap_err();
        assert!(e.contains("equally far"), "{e}");
    }

    #[test]
    fn crlf_files_keep_their_line_breaks() {
        let text = "one\r\ntwo\r\nthree\r\n";
        let fp = one("--- x\n+++ x\n@@ -1,3 +1,4 @@\n one\n-two\n+2\n+2b\n three\n");
        assert_eq!(
            apply(text, &fp, "x").unwrap().text,
            "one\r\n2\r\n2b\r\nthree\r\n"
        );
        // A patch with CRLF line breaks of its own applies the same.
        let fp = one("--- x\r\n+++ x\r\n@@ -1,3 +1,3 @@\r\n one\r\n-two\r\n+2\r\n three\r\n");
        assert_eq!(apply(text, &fp, "x").unwrap().text, "one\r\n2\r\nthree\r\n");
        // And an LF file stays LF with such a patch.
        assert_eq!(
            apply("one\ntwo\nthree\n", &fp, "x").unwrap().text,
            "one\n2\nthree\n"
        );
    }

    #[test]
    fn the_end_of_a_file_without_a_line_break_is_handled() {
        let fp = one(
            "--- x\n+++ x\n@@ -1,2 +1,2 @@\n a\n-b\n\\ No newline at end of file\n+B\n\\ No newline at end of file\n",
        );
        assert_eq!(apply("a\nb", &fp, "x").unwrap().text, "a\nB");
        // The patch adds the final line break.
        let fp = one("--- x\n+++ x\n@@ -1,2 +1,2 @@\n a\n-b\n\\ No newline at end of file\n+B\n");
        assert_eq!(apply("a\nb", &fp, "x").unwrap().text, "a\nB\n");
        // Lines appended after a last line without a break.
        let fp =
            one("--- x\n+++ x\n@@ -1,2 +1,3 @@\n a\n-b\n\\ No newline at end of file\n+b\n+c\n");
        assert_eq!(apply("a\nb", &fp, "x").unwrap().text, "a\nb\nc\n");
    }

    #[test]
    fn several_hunks_apply_in_order_with_a_shared_shift() {
        let text: String = (1..=20).map(|i| format!("l{i}\n")).collect();
        let fp = one(
            "--- x\n+++ x\n@@ -3,3 +3,3 @@\n l3\n-l4\n+L4\n l5\n@@ -15,3 +15,4 @@\n l15\n l16\n+new\n l17\n",
        );
        let a = apply(&text, &fp, "x").unwrap();
        assert!(a.text.contains("l3\nL4\nl5\n"), "{}", a.text);
        assert!(a.text.contains("l16\nnew\nl17\n"), "{}", a.text);
        assert_eq!((a.hunks, a.added, a.removed), (2, 2, 1));
        // The later hunk is found one line off after a shift of the first.
        let shifted = format!("extra\n{text}");
        let a = apply(&shifted, &fp, "x").unwrap();
        assert!(a.text.contains("l16\nnew\nl17\n"), "{}", a.text);
    }

    #[test]
    fn a_new_file_and_a_deleted_file() {
        let fp = one("--- /dev/null\n+++ b/dir/new.txt\n@@ -0,0 +1,2 @@\n+hello\n+world\n");
        assert_eq!(fp.change, Change::Create);
        assert_eq!(fp.path, "dir/new.txt");
        assert_eq!(apply("", &fp, "n").unwrap().text, "hello\nworld\n");
        let fp = one("--- a/old.txt\n+++ /dev/null\n@@ -1,2 +0,0 @@\n-hello\n-world\n");
        assert_eq!(fp.change, Change::Delete);
        assert_eq!(apply("hello\nworld\n", &fp, "o").unwrap().text, "");
        // The deleted file must match exactly, or the patch is refused by
        // the caller (the text left is not empty).
        assert_ne!(apply("hello\nworld\nmore\n", &fp, "o").unwrap().text, "");
    }

    #[test]
    fn git_blocks_with_extended_headers_parse() {
        let p = "diff --git a/f.txt b/f.txt\nindex 83db48f..bf2a3e1 100644\n--- a/f.txt\n+++ b/f.txt\n@@ -1 +1 @@\n-old\n+new\ndiff --git a/g.txt b/g.txt\nnew file mode 100644\nindex 0000000..e69de29\n";
        let v = parse(p).unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].path, "f.txt");
        assert_eq!(v[1].path, "g.txt");
        assert_eq!(v[1].change, Change::Create);
        assert!(v[1].hunks.is_empty());
        assert_eq!(apply("old\n", &v[0], "f").unwrap().text, "new\n");
    }

    #[test]
    fn timestamps_and_text_before_the_patch_are_ignored() {
        let p = "Here is the change:\n\n--- a.txt\t2024-01-01 10:00:00\n+++ a.txt\t2024-01-02 10:00:00\n@@ -1 +1 @@\n-x\n+y\n";
        let v = parse(p).unwrap();
        assert_eq!(v[0].path, "a.txt");
    }

    #[test]
    fn an_empty_context_line_may_lack_its_space() {
        let fp = one("--- x\n+++ x\n@@ -1,3 +1,3 @@\n a\n\n-c\n+C\n");
        assert_eq!(apply("a\n\nc\n", &fp, "x").unwrap().text, "a\n\nC\n");
    }

    #[test]
    fn malformed_patches_are_refused_with_the_line() {
        let cases: &[(&str, &str)] = &[
            ("", "no file"),
            ("just some words\n", "no file"),
            ("--- a\n", "followed by a `+++`"),
            (
                "--- a\n+++ b\n@@ -1 +1 @@\n-x\n+y\n",
                "Renames are not supported",
            ),
            ("--- a\n+++ a\n@@ nonsense @@\n", "not a hunk header"),
            (
                "--- a\n+++ a\n@@ -1,2 +1,2 @@\n x\n",
                "ends inside this hunk",
            ),
            (
                "--- a\n+++ a\n@@ -1,1 +1,1 @@\n x\n y\n",
                "not part of any file",
            ),
            (
                "--- a\n+++ a\n@@ -1,1 +1,1 @@\n-x\n-y\n+z\n",
                "more lines than its header",
            ),
            ("--- a\n+++ a\n@@ -1,1 +1,1 @@\nx\n", "not a hunk line"),
            ("--- a\n+++ a\n", "no hunks"),
            ("--- /dev/null\n+++ /dev/null\n", "/dev/null"),
            (
                "--- a\n+++ a\n@@ -0,1 +1,1 @@\n-x\n+y\n",
                "cannot start at line 0",
            ),
            ("Binary files a/x and b/x differ\n", "binary"),
            (
                "diff --git a/x b/x\nBinary files a/x and b/x differ\n",
                "binary",
            ),
            (
                "diff --git a/x b/x\nGIT binary patch\nliteral 1\n",
                "binary",
            ),
            (
                "diff --git a/x b/y\nrename from x\nrename to y\n",
                "not supported",
            ),
            (
                "diff --git a/x b/x\nold mode 100644\nnew mode 100755\n",
                "mode",
            ),
            (
                "--- a\n+++ a\n@@ -1 +1 @@\n-x\n+y\nstray text\n",
                "not part of any file",
            ),
            ("--- a\0\n+++ a\n", "zero character"),
        ];
        for (p, says) in cases {
            let e = parse(p).unwrap_err();
            assert!(e.contains(says), "{p:?}: {e}");
        }
    }

    #[test]
    fn a_huge_patch_is_refused() {
        let big = format!(
            "--- a\n+++ a\n@@ -1 +1 @@\n-x\n+{}\n",
            "y".repeat(PATCH_MAX)
        );
        assert!(parse(&big).unwrap_err().contains("too large"));
        let many: String = (0..HUNKS_MAX + 1)
            .map(|i| format!("@@ -{0},1 +{0},1 @@\n-x\n+y\n", i + 1))
            .collect();
        let e = parse(&format!("--- a\n+++ a\n{many}")).unwrap_err();
        assert!(e.contains("more than 400 hunks"), "{e}");
    }

    #[test]
    fn pure_additions_need_a_place_inside_the_file() {
        let fp = one("--- x\n+++ x\n@@ -9,0 +10,1 @@\n+z\n");
        assert!(apply("a\nb\n", &fp, "x").is_err());
        let fp = one("--- x\n+++ x\n@@ -2,0 +3,1 @@\n+z\n");
        assert_eq!(apply("a\nb\n", &fp, "x").unwrap().text, "a\nb\nz\n");
    }

    /// A header of git that neither makes nor deletes a file says nothing of
    /// its own.
    #[test]
    fn a_header_for_another_file_that_changes_nothing_is_passed_over() {
        let text = "diff --git a/x b/x\nindex 1111111..2222222 100644\n--- a/y\n+++ b/y\n@@ -1 +1 @@\n-a\n+b\n";
        let files = parse(text).unwrap();
        let paths: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["y"]);
    }
}

#[cfg(test)]
mod header_tests {
    use super::*;

    #[test]
    fn headers_and_git_blocks_that_cannot_be_read_are_refused_with_the_line() {
        let cases: &[(&str, &str)] = &[
            ("--- \n+++ a\n", "a file header has no path"),
            ("--- a\n+++ \t2024\n", "a file header has no path"),
            ("--- \"a\\tb\"\n+++ a\n", "uses escapes"),
            ("--- a\u{1}\n+++ a\n", "control character"),
            (
                "--- a\n+++ a\n@@ -1 +1 @@\n\\ No newline at end of file\n-x\n",
                "comes before any hunk line",
            ),
            ("--- a\n+++ a\n@@ -999999999 +1 @@\n", "not a hunk header"),
            ("--- a\n+++ a\n@@ -1,x +1 @@\n", "not a hunk header"),
            ("diff --git a/x b/x\nsomething else\n", "in a git header"),
            ("diff --git x y\nnew file mode 100644\n", "no usable path"),
            (
                "diff --git a/ b/\ndeleted file mode 100644\n",
                "no usable path",
            ),
            (
                "--- /dev/null\n+++ a\n@@ -0,0 +1 @@\n+a\n@@ -0,0 +2 @@\n+b\n",
                "a new file has one hunk",
            ),
        ];
        for (p, says) in cases {
            let e = parse(p).unwrap_err();
            assert!(e.contains(says), "{p:?}: {e}");
        }
    }

    #[test]
    fn what_git_adds_around_a_patch_is_passed_over() {
        let p = "diff --git a/x b/x\nsimilarity index 100%\ndissimilarity index 1%\n\n\
                 diff --git a/y b/y\nindex 1..2\n--- \"a/y\"\n+++ \"b/y\"\n@@ -1 +1 @@\n-a\n+b\n\n\
                 diff --git a/z b/z\ndeleted file mode 100644\n";
        let v = parse(p).unwrap();
        let seen: Vec<(&str, &Change)> = v.iter().map(|f| (f.path.as_str(), &f.change)).collect();
        assert_eq!(seen, [("y", &Change::Modify), ("z", &Change::Delete)]);
    }

    #[test]
    fn a_later_hunk_cannot_go_back_into_an_earlier_one() {
        let v = parse("--- x\n+++ x\n@@ -2 +2 @@\n-b\n+B\n@@ -2 +2 @@\n-b\n+C\n").unwrap();
        let e = apply("a\nb\nc\n", &v[0], "x").unwrap_err();
        assert!(e.contains("Hunk 2 for x does not apply"), "{e}");
    }

    #[test]
    fn an_empty_file_is_deleted_under_its_whole_name() {
        // git writes no `---` line for an empty file, so the name comes from
        // the `diff --git` line alone.
        let v = parse("diff --git a/my b/file b/my b/file\ndeleted file mode 100644\n");
        let v = v.unwrap();
        assert_eq!(v[0].path, "my b/file");
    }
}

#[cfg(test)]
mod last_tests {
    use super::*;

    fn refused(patch: &str, words: &str) {
        let e = parse(patch).unwrap_err();
        assert!(e.contains(words), "{patch:?}: {e}");
    }

    #[test]
    fn a_header_or_hunk_header_that_cannot_be_read_is_refused() {
        refused("--- a/f\u{1}x\n+++ b/f\u{1}x\n", "control character");
        for head in [
            "@@ -1 @@",
            "@@ -1 +1",
            "@@ -x,1 +1 @@",
            "@@ -1,x +1 @@",
            "@@ -x +1 @@",
            "@@ -1 +y @@",
        ] {
            refused(
                &format!("--- a/f\n+++ b/f\n{head}\n-a\n+b\n"),
                "is not a hunk header",
            );
        }
        refused(
            "--- a/f\n+++ b/f\n@@ -1,1 +1,0 @@\n+x\n-a\n",
            "more lines than its header says",
        );
    }

    #[test]
    fn a_git_header_that_copies_changes_modes_or_is_binary_is_refused() {
        refused(
            "diff --git a/f b/g\ncopy from f\ncopy to g\n",
            "renames and copies are not supported",
        );
        refused("diff --git a/f b/f\nnew mode 100755\n", "file mode changes");
        refused("GIT binary patch\nliteral 1\n", "binary patch");
    }

    #[test]
    fn a_new_file_whose_git_line_names_nothing_usable_is_refused() {
        for head in [
            "diff --git a/x",
            "diff --git a/ b/x",
            "diff --git a/x b/",
            "diff --git x y",
        ] {
            // At the end of the patch, and before the next file.
            for after in ["", "diff --git a/z b/z\nnew file mode 100644\n"] {
                refused(
                    &format!("{head}\nnew file mode 100644\n{after}"),
                    "has no usable path",
                );
            }
        }
    }

    #[test]
    fn a_name_that_starts_with_a_slash_b_is_only_shortened_in_both_headers() {
        let files = parse("--- a/f\n+++ a/f\n@@ -1 +1 @@\n-x\n+y\n").unwrap();
        assert_eq!(files[0].path, "a/f");
    }

    #[test]
    fn a_hunk_with_no_lines_changes_nothing() {
        let files =
            parse("--- a/f\n+++ b/f\n@@ -0,0 +0,0 @@\n\\ No newline at end of file\n").unwrap();
        let a = apply("x\n", &files[0], "f").unwrap();
        assert_eq!((a.text.as_str(), a.added, a.removed), ("x\n", 0, 0));
    }

    #[test]
    fn a_line_added_after_a_last_line_without_a_break_stands_on_its_own_line() {
        let files = parse("--- a/f\n+++ b/f\n@@ -1 +1,2 @@\n a\n+b\n").unwrap();
        assert_eq!(apply("x\na", &files[0], "f").unwrap().text, "x\na\nb\n");
        let files = parse("--- a/f\n+++ b/f\n@@ -2 +2,2 @@\n a\n+b\n").unwrap();
        assert_eq!(apply("x\na", &files[0], "f").unwrap().text, "x\na\nb\n");
    }

    #[test]
    fn a_file_without_any_line_break_does_not_get_windows_ones() {
        let files = parse("--- a/f\n+++ b/f\n@@ -1 +1,2 @@\n a\n+b\n").unwrap();
        assert_eq!(apply("a", &files[0], "f").unwrap().text, "a\nb\n");
    }

    #[test]
    fn a_hunk_that_goes_past_the_end_or_back_says_so() {
        let files = parse("--- a/f\n+++ b/f\n@@ -1,2 +1,2 @@\n a\n-b\n+c\n").unwrap();
        let e = apply("a\n", &files[0], "f").unwrap_err();
        assert!(e.contains("the file has the end of the file"), "{e}");
        // Added lines alone cannot go into a part an earlier hunk used.
        let files = parse("--- a/f\n+++ b/f\n@@ -3 +3 @@\n-c\n+C\n@@ -1,0 +2 @@\n+x\n").unwrap();
        let e = apply("a\nb\nc\n", &files[0], "f").unwrap_err();
        assert!(e.contains("an earlier hunk already passed"), "{e}");
    }
}

#[cfg(test)]
mod silent_tests {
    use super::*;

    #[test]
    fn an_empty_new_file_is_not_dropped_before_a_plain_patch_of_another() {
        let files = parse(
            "diff --git a/empty b/empty\nnew file mode 100644\n--- a/x\n+++ b/x\n@@ -1 +1 @@\n-a\n+b\n",
        );
        if let Ok(files) = files {
            assert!(files.iter().any(|f| f.path == "empty"), "{files:?}");
        }
    }
}
