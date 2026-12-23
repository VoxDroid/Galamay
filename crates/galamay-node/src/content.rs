//! What an approval shows of the text a call writes (section 3,
//! `CallPreview`, `content`), and the edits of `fs.edit` (section 6).

use std::time::{Duration, Instant};

use galamay_protocol::wire::{
    ContentKind, ContentLine, ContentPreview, LineOp, MAX_CONTENT_CHARS, MAX_CONTENT_LINE_CHARS,
    MAX_CONTENT_LINES,
};
use similar::{Algorithm, ChangeTag, TextDiff};

use crate::text::{cut_shown_end, shown_str, thousands};

/// Largest side of a change that is compared line by line, in bytes.
pub(crate) const DIFF_MAX_BYTES: usize = 1024 * 1024;
/// Most lines on either side of a change that is compared line by line.
pub(crate) const DIFF_MAX_LINES: usize = 20_000;
/// Unchanged lines shown around each change.
const CONTEXT: usize = 3;
/// Longest time spent comparing; past it the comparison is coarser.
const DIFF_DEADLINE: Duration = Duration::from_secs(2);

/// A line as shown: escaped as section 7 item 11 says (tabs kept), and cut
/// to [`MAX_CONTENT_LINE_CHARS`] characters.
fn shown_line(text: &str) -> (String, bool) {
    let shown: Vec<String> = text.split('\t').map(shown_str).collect();
    cut_shown_end(&shown.join("\t"), MAX_CONTENT_LINE_CHARS)
}

/// A line without its line break.
fn bare(line: &str) -> &str {
    let line = line.strip_suffix('\n').unwrap_or(line);
    line.strip_suffix('\r').unwrap_or(line)
}

fn count_lines(text: &str) -> usize {
    text.split_inclusive('\n').count()
}

struct Builder {
    lines: Vec<ContentLine>,
    chars: usize,
    complete: bool,
}

impl Builder {
    fn new() -> Self {
        Builder {
            lines: Vec::new(),
            chars: 0,
            complete: true,
        }
    }

    /// Adds a line; false once the preview is full (then nothing more is
    /// added and it is marked incomplete).
    fn push(&mut self, op: LineOp, old: Option<u64>, new: Option<u64>, text: &str) -> bool {
        let (text, cut) = shown_line(text);
        let n = text.chars().count();
        if self.lines.len() >= MAX_CONTENT_LINES || self.chars + n > MAX_CONTENT_CHARS {
            self.complete = false;
            return false;
        }
        self.complete &= !cut;
        self.chars += n;
        self.lines.push(ContentLine { op, old, new, text });
        true
    }

    fn gap(&mut self, n: usize) -> bool {
        let text = if n == 1 {
            "… 1 unchanged line …".to_string()
        } else {
            format!("… {} unchanged lines …", thousands(n as u64))
        };
        self.push(LineOp::Gap, None, None, &text)
    }
}

/// The start of a new file.
pub(crate) fn new_file(content: &str) -> ContentPreview {
    let mut b = Builder::new();
    let mut total = 0u64;
    for (i, line) in content.split_inclusive('\n').enumerate() {
        total += 1;
        if b.complete {
            b.push(LineOp::Add, None, Some(i as u64 + 1), bare(line));
        }
    }
    ContentPreview {
        kind: ContentKind::New,
        lines: b.lines,
        added: total,
        removed: 0,
        complete: b.complete,
    }
}

/// A change too large or not text enough to compare line by line.
pub(crate) fn summary() -> ContentPreview {
    ContentPreview {
        kind: ContentKind::Summary,
        lines: Vec::new(),
        added: 0,
        removed: 0,
        complete: false,
    }
}

/// The changed lines between `old` and `new`, with [`CONTEXT`] unchanged
/// lines around each change and gaps between them.
pub(crate) fn diff(old: &str, new: &str) -> ContentPreview {
    let mut b = Builder::new();
    match diff_into(&mut b, old, new) {
        Some((added, removed)) => ContentPreview {
            kind: ContentKind::Diff,
            lines: b.lines,
            added,
            removed,
            complete: b.complete,
        },
        None => summary(),
    }
}

/// The changes of several files, each after a gap line that names it
/// (section 3: `fs.replace` and `fs.edit` with `files`). `None` when one
/// of them is too large to compare line by line.
pub(crate) fn diff_files(files: &[(String, &str, &str)]) -> ContentPreview {
    let mut b = Builder::new();
    let (mut added, mut removed) = (0u64, 0u64);
    for (shown, old, new) in files {
        if b.complete {
            b.push(LineOp::Gap, None, None, &format!("File {shown}"));
        }
        // A full builder takes no more lines but the counts still add up.
        let Some((a, r)) = diff_into(&mut b, old, new) else {
            return summary();
        };
        added += a;
        removed += r;
    }
    ContentPreview {
        kind: ContentKind::Diff,
        lines: b.lines,
        added,
        removed,
        complete: b.complete,
    }
}

/// Adds the changed lines between `old` and `new` to `b`, with
/// [`CONTEXT`] unchanged lines around each change and gaps between them,
/// and returns how many lines were added and removed; `None` when either
/// side is too large to compare line by line.
fn diff_into(b: &mut Builder, old: &str, new: &str) -> Option<(u64, u64)> {
    if old.len() > DIFF_MAX_BYTES
        || new.len() > DIFF_MAX_BYTES
        || count_lines(old) > DIFF_MAX_LINES
        || count_lines(new) > DIFF_MAX_LINES
    {
        return None;
    }
    let d = TextDiff::configure()
        .algorithm(Algorithm::Myers)
        .deadline(Instant::now() + DIFF_DEADLINE)
        .diff_lines(old, new);
    let (mut added, mut removed) = (0u64, 0u64);
    for c in d.iter_all_changes() {
        match c.tag() {
            ChangeTag::Insert => added += 1,
            ChangeTag::Delete => removed += 1,
            ChangeTag::Equal => {}
        }
    }
    let mut shown_to = 0usize;
    'groups: for group in d.grouped_ops(CONTEXT) {
        let Some(first) = group.first() else {
            continue;
        };
        let start = first.old_range().start;
        if start > shown_to && !b.gap(start - shown_to) {
            break;
        }
        for op in &group {
            for c in d.iter_changes(op) {
                let text = bare(c.value());
                let old_n = c.old_index().map(|i| i as u64 + 1);
                let new_n = c.new_index().map(|i| i as u64 + 1);
                let ok = match c.tag() {
                    ChangeTag::Equal => b.push(LineOp::Same, old_n, new_n, text),
                    ChangeTag::Delete => b.push(LineOp::Del, old_n, None, text),
                    ChangeTag::Insert => b.push(LineOp::Add, None, new_n, text),
                };
                if !ok {
                    break 'groups;
                }
            }
            shown_to = op.old_range().end;
        }
    }
    let old_total = d.old_slices().len();
    if b.complete && shown_to < old_total && (added + removed) > 0 {
        b.gap(old_total - shown_to);
    }
    Some((added, removed))
}

/// Whether every line break of `text` is CRLF (and it has at least one).
pub(crate) fn all_crlf(text: &str) -> bool {
    let lf = text.matches('\n').count();
    lf > 0 && text.matches("\r\n").count() == lf
}

/// `s` with its line breaks written as CRLF.
pub(crate) fn to_crlf(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\n', "\r\n")
}

/// Applies the edits of `fs.edit` (section 6) to `old`: each old text must
/// occur exactly once in `old`, matches may not overlap, and all are
/// replaced together. In a file whose line breaks are all CRLF, line breaks
/// in the edits are read as CRLF. The error names the edit and says what
/// to do.
pub(crate) fn apply_edits(old: &str, edits: &[(String, String)]) -> Result<String, String> {
    let crlf = all_crlf(old);
    let mut spans: Vec<(usize, usize, String, usize)> = Vec::new();
    for (i, (from, to)) in edits.iter().enumerate() {
        let (from, to) = if crlf {
            (to_crlf(from), to_crlf(to))
        } else {
            (from.clone(), to.clone())
        };
        let n = i + 1;
        let Some(at) = old.find(&from) else {
            return Err(format!(
                "The old text of edit {n} was not found in the file. Copy it exactly from the file, without line numbers, and include enough of it to be found once."
            ));
        };
        let next = old[at..]
            .char_indices()
            .nth(1)
            .map_or(old.len(), |(k, _)| at + k);
        if old[next..].contains(&from) {
            let count = old.matches(from.as_str()).count().max(2);
            return Err(format!(
                "The old text of edit {n} was found {count} times in the file; it must be found once. Include more of the text around it."
            ));
        }
        spans.push((at, at + from.len(), to, n));
    }
    spans.sort_by_key(|s| s.0);
    for w in spans.windows(2) {
        if w[1].0 < w[0].1 {
            return Err(format!(
                "Edits {} and {} change overlapping text. Join them into one edit.",
                w[0].3.min(w[1].3),
                w[0].3.max(w[1].3)
            ));
        }
    }
    let mut out = String::with_capacity(old.len());
    let mut at = 0usize;
    for (start, end, to, _) in &spans {
        out.push_str(&old[at..*start]);
        out.push_str(to);
        at = *end;
    }
    out.push_str(&old[at..]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(a: &str, b: &str) -> (String, String) {
        (a.to_string(), b.to_string())
    }

    #[test]
    fn edits_apply_together_and_must_each_match_once() {
        let old = "a\nb\nc\n";
        assert_eq!(
            apply_edits(old, &[e("b", "B"), e("c", "b")]).unwrap(),
            "a\nB\nb\n"
        );
        assert!(
            apply_edits(old, &[e("x", "y")])
                .unwrap_err()
                .contains("not found")
        );
        assert!(
            apply_edits("aa", &[e("a", "b")])
                .unwrap_err()
                .contains("found 2 times")
        );
        // An overlapping second match counts too.
        assert!(apply_edits("aaa", &[e("aa", "b")]).is_err());
        assert!(
            apply_edits("abc", &[e("ab", "x"), e("bc", "y")])
                .unwrap_err()
                .contains("overlapping")
        );
    }

    #[test]
    fn edits_follow_crlf_files() {
        let old = "one\r\ntwo\r\nthree\r\n";
        assert_eq!(
            apply_edits(old, &[e("one\ntwo", "1\n2")]).unwrap(),
            "1\r\n2\r\nthree\r\n"
        );
        // A file with mixed line breaks is matched exactly.
        assert!(apply_edits("a\r\nb\nc", &[e("a\nb", "x")]).is_err());
    }

    #[test]
    fn a_diff_shows_changes_with_context_and_gaps() {
        let old: String = (1..=30).map(|i| format!("line {i}\n")).collect();
        let new = old.replace("line 15\n", "line fifteen\n");
        let c = diff(&old, &new);
        assert_eq!(c.kind, ContentKind::Diff);
        assert_eq!((c.added, c.removed), (1, 1));
        assert!(c.complete);
        assert_eq!(c.lines[0].op, LineOp::Gap);
        assert_eq!(c.lines[0].text, "… 11 unchanged lines …");
        let del = c.lines.iter().find(|l| l.op == LineOp::Del).unwrap();
        assert_eq!(
            (del.old, del.new, del.text.as_str()),
            (Some(15), None, "line 15")
        );
        let add = c.lines.iter().find(|l| l.op == LineOp::Add).unwrap();
        assert_eq!(
            (add.old, add.new, add.text.as_str()),
            (None, Some(15), "line fifteen")
        );
        assert_eq!(c.lines.last().unwrap().text, "… 12 unchanged lines …");
    }

    #[test]
    fn previews_stay_within_their_bounds() {
        let big: String = (0..5000)
            .map(|i| format!("{i} {}\n", "x".repeat(400)))
            .collect();
        let c = new_file(&big);
        assert!(!c.complete);
        assert!(c.lines.len() <= MAX_CONTENT_LINES);
        assert!(
            c.lines
                .iter()
                .all(|l| l.text.chars().count() <= MAX_CONTENT_LINE_CHARS)
        );
        assert!(
            c.lines
                .iter()
                .map(|l| l.text.chars().count())
                .sum::<usize>()
                <= MAX_CONTENT_CHARS
        );
        assert_eq!(c.added, 5000);
        let c = diff(&"x\n".repeat(DIFF_MAX_LINES + 1), "y\n");
        assert_eq!(c.kind, ContentKind::Summary);
        // Hidden characters are escaped; tabs are kept.
        let c = new_file("a\u{202E}b\tc");
        assert_eq!(c.lines[0].text, "a\\u{202E}b\tc");
    }

    #[test]
    fn a_full_preview_stops_and_still_counts_every_change() {
        // Far apart changes, so there are many groups and many gaps.
        let old: String = (0..2_000).map(|i| format!("l{i}\n")).collect();
        let new: String = (0..2_000)
            .map(|i| match i % 20 {
                10 => format!("L{i}\n"),
                _ => format!("l{i}\n"),
            })
            .collect();
        let c = diff(&old, &new);
        assert!(!c.complete);
        assert_eq!((c.added, c.removed), (100, 100));
        assert_eq!(c.lines.len(), MAX_CONTENT_LINES);
        // A file added after the preview is full still counts.
        let files = [
            ("a".to_string(), old.as_str(), new.as_str()),
            ("b".to_string(), "x\n", "y\n"),
        ];
        let c = diff_files(&files);
        assert!(!c.complete);
        assert_eq!((c.added, c.removed), (101, 101));
        assert_eq!(c.lines.len(), MAX_CONTENT_LINES);
        // One file too large to compare makes the whole preview a summary.
        let big = "x\n".repeat(DIFF_MAX_LINES + 1);
        let files = [
            ("a".to_string(), "x\n", "y\n"),
            ("b".to_string(), "", big.as_str()),
        ];
        assert_eq!(diff_files(&files).kind, ContentKind::Summary);
        let bytes = "x".repeat(DIFF_MAX_BYTES + 1);
        assert_eq!(diff(&bytes, "").kind, ContentKind::Summary);
        assert_eq!(diff("", &bytes).kind, ContentKind::Summary);
        assert_eq!(diff("", &big).kind, ContentKind::Summary);
    }

    #[test]
    fn a_change_that_fills_the_preview_at_a_gap_or_in_a_run_ends_there() {
        // Every possible place of the last line: a gap or a changed line.
        for width in 1..=12 {
            let old: String = (0..2_000).map(|i| format!("l{i}\n")).collect();
            let new: String = (0..2_000)
                .map(|i| {
                    if i % 40 >= 10 && i % 40 < 10 + width {
                        format!("L{i}\n")
                    } else {
                        format!("l{i}\n")
                    }
                })
                .collect();
            let c = diff(&old, &new);
            assert!(!c.complete, "{width}");
            assert!(c.lines.len() <= MAX_CONTENT_LINES, "{width}");
        }
        // The same without any change has no lines and no closing gap.
        let c = diff("a\n", "a\n");
        assert_eq!((c.added, c.removed, c.lines.len()), (0, 0, 0));
    }
}

#[cfg(test)]
mod last_tests {
    use super::*;

    #[test]
    fn a_preview_holds_no_more_characters_than_may_be_shown() {
        let content = format!("{}\n", "x".repeat(MAX_CONTENT_LINE_CHARS - 1)).repeat(100);
        for preview in [new_file(&content), diff("", &content)] {
            let chars: usize = preview.lines.iter().map(|l| l.text.chars().count()).sum();
            assert!(chars <= MAX_CONTENT_CHARS, "{chars}");
            assert!(preview.lines.len() < 100 && !preview.complete);
            assert_eq!(preview.added, 100);
        }
    }
}
