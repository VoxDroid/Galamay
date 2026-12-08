//! Plain-language text helpers: error wording, quoting untrusted strings, times.

use std::io;
use std::time::{SystemTime, UNIX_EPOCH};

/// Describes an I/O error in plain language. Never a debug dump.
pub(crate) fn io_text(e: &io::Error) -> String {
    if let Some(code) = e.raw_os_error() {
        #[cfg(windows)]
        {
            match code {
                32 => return "it is in use by another program".into(),
                33 => return "part of it is locked by another program".into(),
                5 => {
                    return "access was denied (it may be read-only, in use, or protected by Windows)"
                        .into();
                }
                112 => return "the disk is full".into(),
                206 => return "the name or path is too long".into(),
                1920 | 1921 => return "it is a link that cannot be followed".into(),
                _ => {}
            }
        }
        #[cfg(unix)]
        {
            match code {
                1 | 13 => return "permission was denied".into(),
                16 => return "it is in use".into(),
                28 => return "the disk is full".into(),
                30 => return "the disk is read-only".into(),
                36 => return "the name is too long".into(),
                39 | 66 => return "the folder is not empty".into(),
                _ => {}
            }
        }
        let _ = code;
    }
    match e.kind() {
        io::ErrorKind::NotFound => "it does not exist".into(),
        io::ErrorKind::PermissionDenied => "permission was denied".into(),
        io::ErrorKind::AlreadyExists => "something with that name already exists".into(),
        io::ErrorKind::InvalidInput | io::ErrorKind::InvalidData => {
            "the operating system rejected the request".into()
        }
        io::ErrorKind::UnexpectedEof => "the file ended unexpectedly".into(),
        io::ErrorKind::OutOfMemory => "there was not enough memory".into(),
        _ => {
            // io::Error's Display is the operating system's own sentence,
            // for example "The network path was not found. (os error 53)".
            let text = e.to_string();
            if text.is_empty() {
                "an unknown error happened".into()
            } else {
                lower_first(&text)
            }
        }
    }
}

fn lower_first(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => c.to_lowercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Unicode characters that change the direction of the text around them:
/// the bidirectional embeddings, overrides, isolates and marks (section 7
/// item 11). Zero-width joiners and spaces are not among them: emoji need
/// them.
pub(crate) fn is_direction_char(c: char) -> bool {
    matches!(
        c,
        '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{061C}'
    )
}

/// Characters never shown as themselves and never put into a new name:
/// control characters and direction-changing characters.
pub(crate) fn is_hidden_char(c: char) -> bool {
    c.is_control() || is_direction_char(c)
}

/// One character of a string as it is shown: itself, or an escape
/// `\u{HEX}` (section 7 item 11).
#[derive(Debug, Clone, Copy)]
enum Piece {
    Plain(char),
    Escaped(char),
}

impl Piece {
    /// Length in characters as shown.
    fn len(self) -> usize {
        match self {
            Piece::Plain(_) => 1,
            Piece::Escaped(c) => {
                // `\u{` + hex digits + `}`
                let mut digits = 1;
                let mut v = u32::from(c) >> 4;
                while v > 0 {
                    digits += 1;
                    v >>= 4;
                }
                digits + 4
            }
        }
    }

    fn push(self, out: &mut String) {
        match self {
            Piece::Plain(c) => out.push(c),
            Piece::Escaped(c) => out.push_str(&format!("\\u{{{:X}}}", u32::from(c))),
        }
    }
}

/// The pieces of `s` as shown. Control and direction-changing characters are
/// escaped, and so is a backslash directly followed by `u{`, written
/// `\u{5C}`: in shown text, `\u{` always starts an escape, so two different
/// strings are never shown the same. Every other backslash is shown as it
/// is, so paths stay readable.
fn pieces(s: &str) -> impl Iterator<Item = Piece> + '_ {
    s.char_indices().map(move |(i, c)| {
        if is_hidden_char(c) || (c == '\\' && s[i + 1..].starts_with("u{")) {
            Piece::Escaped(c)
        } else {
            Piece::Plain(c)
        }
    })
}

/// Quotes an untrusted string for a message: control and direction-changing
/// characters are shown as visible escapes such as `\u{202E}` (see
/// [`pieces`]), and the result is cut after `max` characters of the input.
pub(crate) fn quote(s: &str, max: usize) -> String {
    let mut out = String::new();
    for (count, p) in pieces(s).enumerate() {
        if count >= max {
            out.push('…');
            break;
        }
        p.push(&mut out);
    }
    out
}

/// Escapes control and direction-changing characters in a name (see
/// [`pieces`]).
pub(crate) fn escape_name(s: &str) -> String {
    quote(s, usize::MAX)
}

/// [`escape_name`], cut so the result has at most `max` characters (at
/// least 1), counting the escapes: a cut result ends with `…`, never inside
/// an escape. Returns whether it was cut.
pub(crate) fn escape_within(s: &str, max: usize) -> (String, bool) {
    let max = max.max(1);
    let mut out = String::new();
    let mut used = 0usize;
    let mut it = pieces(s).peekable();
    while let Some(p) = it.next() {
        let n = p.len();
        // Room for the piece, and for `…` if more follows.
        let room = if it.peek().is_some() { max - 1 } else { max };
        if used + n > room {
            out.push('…');
            return (out, true);
        }
        p.push(&mut out);
        used += n;
    }
    (out, false)
}

/// [`escape_name`] for a path in a preview: when the result would be longer
/// than `max` characters, its start and end are kept around `…`, followed by
/// a note giving the full length, such as `(shortened: 32,000 characters in
/// full)`. The result never has more than `max` characters (for `max` of at
/// least 80) and never cuts an escape.
pub(crate) fn escape_middle(s: &str, max: usize) -> String {
    let all: Vec<Piece> = pieces(s).collect();
    let total: usize = all.iter().map(|p| p.len()).sum();
    let mut out = String::new();
    if total <= max {
        for p in &all {
            p.push(&mut out);
        }
        return out;
    }
    let note = format!(
        " (shortened: {} characters in full)",
        thousands(s.chars().count() as u64)
    );
    let room = max.saturating_sub(1 + note.chars().count());
    let mut head = 0usize;
    let mut used = 0usize;
    while head < all.len() && used + all[head].len() <= room / 2 {
        used += all[head].len();
        head += 1;
    }
    let mut tail = all.len();
    while tail > head && used + all[tail - 1].len() <= room {
        used += all[tail - 1].len();
        tail -= 1;
    }
    for p in &all[..head] {
        p.push(&mut out);
    }
    out.push('…');
    for p in &all[tail..] {
        p.push(&mut out);
    }
    out.push_str(&note);
    out
}

/// Cuts text that is already safe to show (its escapes made) to at most
/// `max` characters by leaving out its middle, with a note saying how much
/// was left out. An escape `\u{…}` is never split.
pub(crate) fn cut_middle(text: &str, max: usize) -> String {
    let total = text.chars().count();
    if total <= max {
        return text.to_string();
    }
    // Units: an escape whole, or one character.
    let mut units: Vec<&str> = Vec::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let n = if rest.starts_with("\\u{") {
            rest.find('}')
                .filter(|&end| end <= 11 && rest[3..end].chars().all(|h| h.is_ascii_hexdigit()))
                .map_or(c.len_utf8(), |end| end + 1)
        } else {
            c.len_utf8()
        };
        units.push(&rest[..n]);
        rest = &rest[n..];
    }
    let len = |u: &str| u.chars().count();
    // The note is at most this long whatever the count.
    let note_max = " (… 18,446,744,073,709,551,615 characters left out …) ".len();
    let room = max.saturating_sub(note_max);
    let mut head = 0usize;
    let mut used = 0usize;
    while head < units.len() && used + len(units[head]) <= room / 2 {
        used += len(units[head]);
        head += 1;
    }
    let mut tail = units.len();
    while tail > head && used + len(units[tail - 1]) <= room {
        used += len(units[tail - 1]);
        tail -= 1;
    }
    let left_out: usize = units[head..tail].iter().map(|u| len(u)).sum();
    format!(
        "{} (… {} characters left out …) {}",
        units[..head].concat(),
        thousands(left_out as u64),
        units[tail..].concat()
    )
}

/// Formats a number with thousands separators: 1234567 → "1,234,567".
pub(crate) fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// "1 byte" / "1,234 bytes".
pub(crate) fn bytes(n: u64) -> String {
    if n == 1 {
        "1 byte".into()
    } else {
        format!("{} bytes", thousands(n))
    }
}

/// Seconds since the Unix epoch, now.
pub(crate) fn now_secs() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_secs()).unwrap_or(i64::MAX),
        Err(_) => 0,
    }
}

/// Nanoseconds since the Unix epoch for a time, or `None` before 1970.
pub(crate) fn nanos(t: SystemTime) -> Option<i128> {
    t.duration_since(UNIX_EPOCH)
        .ok()
        .map(|d| i128::try_from(d.as_nanos()).unwrap_or(i128::MAX))
}

/// A time as `2026-12-01T10:22:13Z` (UTC), or "unknown".
pub(crate) fn utc(t: Option<SystemTime>) -> String {
    let Some(t) = t else {
        return "unknown".into();
    };
    let secs: i64 = match t.duration_since(UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_secs()).unwrap_or(i64::MAX),
        Err(e) => -i64::try_from(e.duration().as_secs()).unwrap_or(i64::MAX),
    };
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// Days since 1970-01-01 to (year, month, day). Howard Hinnant's algorithm.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (
        y,
        u32::try_from(m).unwrap_or(1),
        u32::try_from(d).unwrap_or(1),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn utc_formats_known_dates() {
        assert_eq!(utc(Some(UNIX_EPOCH)), "1970-01-01T00:00:00Z");
        let t = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        assert_eq!(utc(Some(t)), "2023-11-14T22:13:20Z");
        let leap = UNIX_EPOCH + Duration::from_secs(951_782_400); // 2000-02-29
        assert_eq!(utc(Some(leap)), "2000-02-29T00:00:00Z");
        assert_eq!(utc(None), "unknown");
    }

    #[test]
    fn thousands_groups_digits() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1000), "1,000");
        assert_eq!(thousands(1_048_576), "1,048,576");
        assert_eq!(bytes(1), "1 byte");
        assert_eq!(bytes(2), "2 bytes");
    }

    /// Reads shown text back: `\u{HEX}` is an escape, everything else is
    /// itself. Shown text that is not exactly what [`escape_name`] makes
    /// gives `None`.
    fn unescape(shown: &str) -> Option<String> {
        let mut out = String::new();
        let mut rest = shown;
        while let Some(c) = rest.chars().next() {
            if let Some(after) = rest.strip_prefix("\\u{") {
                let end = after.find('}')?;
                let c = char::from_u32(u32::from_str_radix(&after[..end], 16).ok()?)?;
                out.push(c);
                rest = &after[end + 1..];
            } else {
                out.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
        Some(out)
    }

    #[test]
    fn a_name_that_spells_an_escape_is_shown_differently_from_the_character() {
        let real = escape_name("a\u{202E}b");
        let spelled = escape_name("a\\u{202E}b");
        assert_eq!(real, "a\\u{202E}b");
        assert_eq!(spelled, "a\\u{5C}u{202E}b");
        assert_ne!(real, spelled);
        // Other backslashes stay as they are, so Windows paths read normally.
        assert_eq!(escape_name("C:\\Users\\me\\x.txt"), "C:\\Users\\me\\x.txt");
        assert_eq!(escape_name("\\\\server\\u"), "\\\\server\\u");
        assert_eq!(escape_name("a\\\u{7}"), "a\\\\u{7}");
        assert_eq!(unescape(&escape_name("a\\\u{7}")).unwrap(), "a\\\u{7}");
        assert_eq!(
            escape_within("x\\u{41}", 20),
            ("x\\u{5C}u{41}".into(), false)
        );
    }

    proptest::proptest! {
        #[test]
        fn two_different_strings_are_never_shown_the_same(
            a in proptest::collection::vec(proptest::sample::select(vec![
                '\\', 'u', '{', '}', '2', '0', 'E', '5', 'C', 'a', ' ', '/', '\u{202E}', '\u{7}', '\n', 'é',
            ]), 0..24),
            b in proptest::collection::vec(proptest::sample::select(vec![
                '\\', 'u', '{', '}', '2', '0', 'E', '5', 'C', 'a', '\u{202E}', '\u{7}',
            ]), 0..24),
        ) {
            let a: String = a.into_iter().collect();
            let b: String = b.into_iter().collect();
            let sa = escape_name(&a);
            // Shown text reads back to exactly the string it came from, so
            // the display is one to one.
            proptest::prop_assert_eq!(unescape(&sa), Some(a.clone()));
            proptest::prop_assert!(!sa.chars().any(is_hidden_char));
            if a != b {
                proptest::prop_assert_ne!(sa, escape_name(&b));
            }
            // A shortened form never splits an escape: what is kept reads
            // back to a piece of the original.
            let (cut, _) = escape_within(&a, 9);
            let kept = cut.trim_end_matches('…');
            proptest::prop_assert!(a.starts_with(&unescape(kept).unwrap()));
        }
    }

    #[test]
    fn long_paths_keep_their_start_and_end_and_state_their_length() {
        let long = format!("C:/{}/end.txt", "d".repeat(32_000));
        let s = escape_middle(&long, 512);
        assert!(s.chars().count() <= 512, "{}", s.chars().count());
        assert!(s.starts_with("C:/ddd"));
        assert!(s.contains("…"));
        assert!(
            s.ends_with("d/end.txt (shortened: 32,011 characters in full)"),
            "{s}"
        );
        assert_eq!(escape_middle("C:/short", 512), "C:/short");
        // Escapes are kept whole.
        let odd = "\u{202E}".repeat(10_000);
        let s = escape_middle(&odd, 512);
        assert!(s.chars().count() <= 512);
        let (head, _) = s.split_once('…').unwrap();
        assert!(head.len() % 8 == 0 && unescape(head).is_some(), "{head}");
        // Text already escaped is cut in the middle, escapes whole.
        let text = format!("start {} end", "\\u{202E}".repeat(5_000));
        let c = cut_middle(&text, 2_048);
        assert!(c.chars().count() <= 2_048);
        assert!(c.starts_with("start \\u{202E}") && c.ends_with("\\u{202E} end"));
        assert!(c.contains("characters left out"));
        let (h, _) = c.split_once(" (…").unwrap();
        assert!(unescape(h).is_some(), "{h}");
        assert_eq!(cut_middle("short", 10), "short");
    }

    #[test]
    fn escape_within_counts_the_escapes_and_never_cuts_inside_one() {
        assert_eq!(escape_within("abc", 3), ("abc".into(), false));
        assert_eq!(escape_within("abcd", 3), ("ab…".into(), true));
        assert_eq!(escape_within("", 3), (String::new(), false));
        // `\u{202E}` is 8 characters: it fits whole or not at all.
        assert_eq!(
            escape_within("a\u{202E}b", 10),
            ("a\\u{202E}b".into(), false)
        );
        assert_eq!(escape_within("a\u{202E}b", 9), ("a…".into(), true));
        for max in 1..40 {
            let (s, _) = escape_within(&"\u{202E}x\u{7}".repeat(5), max);
            assert!(s.chars().count() <= max, "{max}: {s}");
            assert!(!s.contains('\u{202E}') && !s.contains('\u{7}'));
        }
    }

    #[test]
    fn quote_escapes_control_characters_and_cuts() {
        assert_eq!(quote("a\nb", 10), "a\\u{A}b");
        assert_eq!(quote("abcdef", 3), "abc…");
    }

    #[test]
    fn rule11_direction_characters_are_shown_as_escapes() {
        assert_eq!(
            escape_name("invoice\u{202E}fdp.exe"),
            "invoice\\u{202E}fdp.exe"
        );
        assert_eq!(escape_name("a\u{2066}b\u{2069}"), "a\\u{2066}b\\u{2069}");
        assert_eq!(escape_name("a\u{7F}b"), "a\\u{7F}b");
        // The direction marks too.
        assert_eq!(
            escape_name("a\u{200E}b\u{200F}c\u{061C}d"),
            "a\\u{200E}b\\u{200F}c\\u{61C}d"
        );
        // Right-to-left text itself is ordinary and shown as is, and so are
        // zero-width joiners, which emoji need.
        assert_eq!(escape_name("שלום.txt"), "שלום.txt");
        assert_eq!(escape_name("a\u{200D}b\u{200B}c"), "a\u{200D}b\u{200B}c");
    }

    #[test]
    fn io_text_is_plain_language() {
        let e = io::Error::from(io::ErrorKind::NotFound);
        assert_eq!(io_text(&e), "it does not exist");
        let e = io::Error::other("Something odd");
        assert_eq!(io_text(&e), "something odd");
    }
}
