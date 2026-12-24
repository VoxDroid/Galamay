//! Plain-language text helpers: error wording, quoting untrusted strings, times.

use std::io;
use std::time::{SystemTime, UNIX_EPOCH};

/// Describes an I/O error in plain language. Never a debug dump.
pub(crate) fn io_text(e: &io::Error) -> String {
    if let Some(words) = e
        .raw_os_error()
        .and_then(|code| code_words(std::env::consts::OS, code))
    {
        return words.into();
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

/// What the error number `code` means on `system`, where the number says more
/// than the kind of error does.
fn code_words(system: &str, code: i32) -> Option<&'static str> {
    Some(match (system, code) {
        ("windows", 32) => "it is in use by another program",
        ("windows", 33) => "part of it is locked by another program",
        ("windows", 5) => {
            "access was denied (it may be read-only, in use, or protected by Windows)"
        }
        ("windows", 112) => "the disk is full",
        ("windows", 206) => "the name or path is too long",
        ("windows", 1920 | 1921) => "it is a link that cannot be followed",
        ("windows", _) => return None,
        (_, 1 | 13) => "permission was denied",
        (_, 16) => "it is in use",
        (_, 28) => "the disk is full",
        (_, 30) => "the disk is read-only",
        ("macos", 63) | ("linux", 36) => "the name is too long",
        ("macos", 66) | ("linux", 39) => "the folder is not empty",
        _ => return None,
    })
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

/// Characters never put into a new name (section 7 item 11): control
/// characters and direction-changing characters.
pub(crate) fn is_hidden_char(c: char) -> bool {
    c.is_control() || is_direction_char(c)
}

/// Characters never shown as themselves (section 7 item 11): those the
/// engine never shows ([`galamay_protocol::text::is_shown_escaped`]) and
/// those never put into a new name.
pub(crate) fn is_shown_escaped(c: char) -> bool {
    is_hidden_char(c) || galamay_protocol::text::is_shown_escaped(c)
}

/// More than this many combining marks in a row are escaped, so a name
/// cannot pile marks over its neighbours.
const MAX_MARKS: usize = 3;

fn is_mark(c: char) -> bool {
    use unicode_properties::{GeneralCategoryGroup, UnicodeGeneralCategory};
    c.general_category_group() == GeneralCategoryGroup::Mark
}

/// One unit of a name as the system stores it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Unit {
    /// A Unicode character.
    Char(char),
    /// A part that is not valid Unicode, as the code shown for it. On
    /// Windows it is an unpaired UTF-16 surrogate (D800 to DFFF); elsewhere
    /// a byte that is not part of valid UTF-8, shown as DC00 plus the byte
    /// (DC80 to DCFF, since such a byte is always 80 or more). No character
    /// has a code in D800 to DFFF, so an invalid part is never shown like a
    /// character.
    Invalid(u32),
}

/// The units of a system string, keeping what is not valid Unicode.
pub(crate) fn os_units(s: &std::ffi::OsStr) -> Vec<Unit> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        char::decode_utf16(s.encode_wide())
            .map(|r| match r {
                Ok(c) => Unit::Char(c),
                Err(e) => Unit::Invalid(u32::from(e.unpaired_surrogate())),
            })
            .collect()
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let mut v = Vec::new();
        for chunk in s.as_bytes().utf8_chunks() {
            v.extend(chunk.valid().chars().map(Unit::Char));
            v.extend(
                chunk
                    .invalid()
                    .iter()
                    .map(|b| Unit::Invalid(0xDC00 + u32::from(*b))),
            );
        }
        v
    }
    #[cfg(not(any(windows, unix)))]
    {
        s.to_string_lossy().chars().map(Unit::Char).collect()
    }
}

fn str_units(s: &str) -> Vec<Unit> {
    s.chars().map(Unit::Char).collect()
}

/// Text as shown (see [`pieces`]), whole.
pub(crate) fn shown_str(s: &str) -> String {
    shown(&str_units(s))
}

/// One unit as it is shown: itself, or an escape `\u{HEX}`.
#[derive(Debug, Clone, Copy)]
enum Piece {
    Plain(char),
    Escaped(u32),
}

impl Piece {
    fn push(self, out: &mut String) {
        match self {
            Piece::Plain(c) => out.push(c),
            Piece::Escaped(code) => out.push_str(&format!("\\u{{{code:X}}}")),
        }
    }
}

/// The pieces of a name as shown (section 7 item 11). Escaped are: the
/// characters of [`is_shown_escaped`] (but for a selector that
/// [`galamay_protocol::text::keeps_form`]), combining marks after the third in a
/// row, every part that is not valid Unicode (see [`Unit::Invalid`]), and a
/// backslash directly followed by `u{`, written `\u{5C}`. So in shown text
/// `\u{` always starts an escape, and shown text read back escape by escape
/// gives exactly the units it came from. Every other backslash is shown as it
/// is, so paths stay readable.
fn pieces(units: &[Unit]) -> Vec<Piece> {
    let mut out = Vec::with_capacity(units.len());
    let mut marks = 0usize;
    for (i, u) in units.iter().enumerate() {
        match *u {
            Unit::Invalid(code) => {
                marks = 0;
                out.push(Piece::Escaped(code));
            }
            Unit::Char(c) => {
                marks = if is_mark(c) { marks + 1 } else { 0 };
                let backslash = c == '\\'
                    && units.get(i + 1) == Some(&Unit::Char('u'))
                    && units.get(i + 2) == Some(&Unit::Char('{'));
                let at = |j: Option<usize>| match j.and_then(|j| units.get(j)) {
                    Some(Unit::Char(x)) => Some(*x),
                    _ => None,
                };
                let hidden = is_shown_escaped(c)
                    && !galamay_protocol::text::keeps_form(
                        at(i.checked_sub(1)),
                        c,
                        at(Some(i + 1)),
                    );
                out.push(if backslash || marks > MAX_MARKS || hidden {
                    Piece::Escaped(u32::from(c))
                } else {
                    Piece::Plain(c)
                });
            }
        }
    }
    out
}

/// Units as shown (see [`pieces`]).
pub(crate) fn shown(units: &[Unit]) -> String {
    let mut out = String::new();
    for p in pieces(units) {
        p.push(&mut out);
    }
    out
}

/// A system string as shown, parts that are not valid Unicode included.
pub(crate) fn shown_os(s: &std::ffi::OsStr) -> String {
    shown(&os_units(s))
}

/// Quotes an untrusted string for a message: see [`pieces`]. The result is
/// cut after `max` characters of the input.
pub(crate) fn quote(s: &str, max: usize) -> String {
    let mut out = String::new();
    for (count, p) in pieces(&str_units(s)).into_iter().enumerate() {
        if count >= max {
            out.push('…');
            break;
        }
        p.push(&mut out);
    }
    out
}

/// A name or path as shown (see [`pieces`]).
#[cfg(test)]
pub(crate) fn escape_name(s: &str) -> String {
    shown(&str_units(s))
}

/// Shown text in tokens: an escape `\u{…}` whole, or one character. Each
/// token stands for one unit of the original.
fn tokens(shown: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = shown;
    while let Some(c) = rest.chars().next() {
        let n = if rest.starts_with("\\u{") {
            rest.find('}')
                .filter(|&end| {
                    (4..=9).contains(&end) && rest[3..end].chars().all(|h| h.is_ascii_hexdigit())
                })
                .map_or(c.len_utf8(), |end| end + 1)
        } else {
            c.len_utf8()
        };
        out.push(&rest[..n]);
        rest = &rest[n..];
    }
    out
}

fn chars(s: &str) -> usize {
    s.chars().count()
}

/// How many of `units`, taken in turn, fit into `room` characters of which
/// `used` are taken; `used` grows by them.
fn fitting<'a>(units: impl Iterator<Item = &'a &'a str>, used: &mut usize, room: usize) -> usize {
    units
        .take_while(|unit| {
            let after = *used + chars(unit);
            let fits = after <= room;
            if fits {
                *used = after;
            }
            fits
        })
        .count()
}

/// Shown text cut at the end to at most `max` characters (at least 1): a
/// cut result ends with `…`, never inside an escape. Returns whether it was
/// cut.
pub(crate) fn cut_shown_end(shown: &str, max: usize) -> (String, bool) {
    let max = max.max(1);
    if chars(shown) <= max {
        return (shown.to_string(), false);
    }
    let mut out = String::new();
    let mut used = 0usize;
    for t in tokens(shown) {
        let n = chars(t);
        if used + n > max - 1 {
            break;
        }
        out.push_str(t);
        used += n;
    }
    out.push('…');
    (out, true)
}

/// [`escape_name`], cut at the end (see [`cut_shown_end`]).
#[cfg(test)]
pub(crate) fn escape_within(s: &str, max: usize) -> (String, bool) {
    cut_shown_end(&escape_name(s), max)
}

/// Shown text of a path for a preview: when it is longer than `max`
/// characters, its start and end are kept around `…`, followed by a note
/// giving the full length in units of the original, such as `(shortened:
/// 32,000 characters in full)`. The result never has more than `max`
/// characters (for `max` of at least 80) and never cuts an escape. Two long
/// paths with the same start, end and length are shown the same; only the
/// real path is ever used to decide or act.
pub(crate) fn shorten_shown(shown: &str, max: usize) -> String {
    if chars(shown) <= max {
        return shown.to_string();
    }
    let all = tokens(shown);
    let note = format!(
        " (shortened: {} characters in full)",
        thousands(all.len() as u64)
    );
    let room = max.saturating_sub(1 + chars(&note));
    let mut used = 0usize;
    let head = fitting(all.iter(), &mut used, room / 2);
    let tail = all.len() - fitting(all[head..].iter().rev(), &mut used, room);
    format!("{}…{}{note}", all[..head].concat(), all[tail..].concat())
}

/// [`escape_name`], shortened in the middle (see [`shorten_shown`]).
#[cfg(test)]
pub(crate) fn escape_middle(s: &str, max: usize) -> String {
    shorten_shown(&escape_name(s), max)
}

/// Cuts text that is already safe to show (its escapes made) to at most
/// `max` characters by leaving out its middle, with a note saying how much
/// was left out. An escape `\u{…}` is never split.
pub(crate) fn cut_middle(text: &str, max: usize) -> String {
    if chars(text) <= max {
        return text.to_string();
    }
    let units = tokens(text);
    // The note is at most this long whatever the count.
    let note_max = " (… 18,446,744,073,709,551,615 characters left out …) ".len();
    let room = max.saturating_sub(note_max);
    let mut used = 0usize;
    let head = fitting(units.iter(), &mut used, room / 2);
    let tail = units.len() - fitting(units[head..].iter().rev(), &mut used, room);
    let left_out: usize = units[head..tail].iter().map(|u| chars(u)).sum();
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
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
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
    // Zero when the clock is set before the epoch.
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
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

    /// Reads shown text back, unit by unit: `\u{HEX}` is an escape (a code
    /// in D800 to DFFF is a part that is not valid Unicode), everything else
    /// is itself.
    fn unescape_units(shown: &str) -> Option<Vec<Unit>> {
        let mut out = Vec::new();
        let mut rest = shown;
        while let Some(c) = rest.chars().next() {
            if let Some(after) = rest.strip_prefix("\\u{") {
                let end = after.find('}')?;
                let code = u32::from_str_radix(&after[..end], 16).ok()?;
                out.push(if (0xD800..=0xDFFF).contains(&code) {
                    Unit::Invalid(code)
                } else {
                    Unit::Char(char::from_u32(code)?)
                });
                rest = &after[end + 1..];
            } else {
                out.push(Unit::Char(c));
                rest = &rest[c.len_utf8()..];
            }
        }
        Some(out)
    }

    fn unescape(shown: &str) -> Option<String> {
        unescape_units(shown)?
            .into_iter()
            .map(|u| match u {
                Unit::Char(c) => Some(c),
                Unit::Invalid(_) => None,
            })
            .collect()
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

    #[test]
    fn invalid_parts_are_shown_as_codes_no_character_has() {
        let units = [
            Unit::Char('a'),
            Unit::Invalid(0xD800),
            Unit::Char('b'),
            Unit::Invalid(0xDCFF),
        ];
        assert_eq!(shown(&units), "a\\u{D800}b\\u{DCFF}");
        assert_eq!(unescape_units(&shown(&units)).unwrap(), units);
        // Distinct from U+FFFD and from a name that spells the escape.
        assert_ne!(shown(&units), escape_name("a\u{FFFD}b\u{FFFD}"));
        assert_ne!(shown(&units), escape_name("a\\u{D800}b\\u{DCFF}"));
    }

    #[cfg(windows)]
    #[test]
    fn an_unpaired_surrogate_in_a_windows_name_is_shown_as_its_code_unit() {
        use std::os::windows::ffi::OsStringExt;
        let name = std::ffi::OsString::from_wide(&[0x61, 0xD83D, 0x62, 0xDE00]);
        assert_eq!(shown_os(&name), "a\\u{D83D}b\\u{DE00}");
        // A proper pair is one character, shown as itself.
        let pair = std::ffi::OsString::from_wide(&[0xD83D, 0xDE00]);
        assert_eq!(shown_os(&pair), "\u{1F600}");
    }

    #[cfg(unix)]
    #[test]
    fn an_invalid_byte_in_a_unix_name_is_shown_as_dc00_plus_the_byte() {
        use std::os::unix::ffi::OsStrExt;
        let name = std::ffi::OsStr::from_bytes(b"a\xffb\xc3");
        assert_eq!(shown_os(name), "a\\u{DCFF}b\\u{DCC3}");
        let ok = std::ffi::OsStr::from_bytes("é".as_bytes());
        assert_eq!(shown_os(ok), "é");
    }

    fn unit_strategy() -> impl proptest::strategy::Strategy<Value = Unit> {
        use proptest::prelude::*;
        prop_oneof![
            8 => proptest::sample::select(vec![
                '\\', 'u', '{', '}', '2', '0', 'E', '5', 'C', 'D', '8', 'a', ' ', '/', 'é',
                '\u{202E}', '\u{7}', '\n', '\u{200B}', '\u{200D}', '\u{FEFF}', '\u{AD}',
                '\u{2028}', '\u{3164}', '\u{2800}', '\u{301}', '\u{E0041}', '\u{FFFD}',
                '\u{FE0F}', '\u{FE00}', '\u{E0100}', '\u{20E3}', '\u{2764}', '1',
            ]).prop_map(Unit::Char),
            1 => (0xD800u32..=0xDFFF).prop_map(Unit::Invalid),
        ]
    }

    proptest::proptest! {
        #[test]
        fn two_different_names_are_never_shown_the_same(
            a in proptest::collection::vec(unit_strategy(), 0..24),
            b in proptest::collection::vec(unit_strategy(), 0..24),
        ) {
            let sa = shown(&a);
            // Shown text reads back to exactly the units it came from, so
            // the display is one to one, invalid parts included.
            proptest::prop_assert_eq!(unescape_units(&sa), Some(a.clone()));
            let out: Vec<char> = sa.chars().collect();
            for (i, &c) in out.iter().enumerate() {
                let before = i.checked_sub(1).map(|p| out[p]);
                let kept = galamay_protocol::text::keeps_form(before, c, out.get(i + 1).copied());
                proptest::prop_assert!(kept || !is_shown_escaped(c), "{sa:?}");
            }
            if a != b {
                proptest::prop_assert_ne!(&sa, &shown(&b));
            }
            // A cut form never splits an escape: what is kept reads back to
            // the start of the original.
            let (cut, _) = cut_shown_end(&sa, 9);
            let kept = unescape_units(cut.trim_end_matches('…')).unwrap();
            proptest::prop_assert!(a.starts_with(&kept));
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
        assert!(s.ends_with("(shortened: 10,000 characters in full)"), "{s}");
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
        // Right-to-left text itself is ordinary and shown as is.
        assert_eq!(escape_name("שלום.txt"), "שלום.txt");
    }

    #[test]
    fn rule11_invisible_characters_are_shown_as_escapes_like_the_apps_do() {
        // Zero-width space and joiner, byte order mark, soft hyphen, a tag,
        // line and paragraph separators, and the letters that look blank.
        assert_eq!(escape_name("a\u{200D}b\u{200B}c"), "a\\u{200D}b\\u{200B}c");
        assert_eq!(
            escape_name("\u{FEFF}\u{AD}\u{E0041}\u{2028}\u{2029}"),
            "\\u{FEFF}\\u{AD}\\u{E0041}\\u{2028}\\u{2029}"
        );
        assert_eq!(
            escape_name("\u{115F}\u{1160}\u{3164}\u{FFA0}\u{2800}"),
            "\\u{115F}\\u{1160}\\u{3164}\\u{FFA0}\\u{2800}"
        );
        // Up to three combining marks in a row are shown; more are escaped.
        assert_eq!(
            escape_name("e\u{301}\u{302}\u{303}"),
            "e\u{301}\u{302}\u{303}"
        );
        assert_eq!(
            escape_name("e\u{301}\u{302}\u{303}\u{304}\u{305}x\u{301}"),
            "e\u{301}\u{302}\u{303}\\u{304}\\u{305}x\u{301}"
        );
        // Ordinary spaces and letters are not touched.
        assert_eq!(escape_name("a b\u{A0}c"), "a b\u{A0}c");
    }

    #[test]
    fn io_text_is_plain_language() {
        let e = io::Error::from(io::ErrorKind::NotFound);
        assert_eq!(io_text(&e), "it does not exist");
        let e = io::Error::other("Something odd");
        assert_eq!(io_text(&e), "something odd");
    }

    #[test]
    fn every_code_of_a_system_has_its_own_words() {
        for (system, code, words) in [
            ("windows", 32, "it is in use by another program"),
            ("windows", 33, "part of it is locked by another program"),
            (
                "windows",
                5,
                "access was denied (it may be read-only, in use, or protected by Windows)",
            ),
            ("windows", 112, "the disk is full"),
            ("windows", 206, "the name or path is too long"),
            ("windows", 1920, "it is a link that cannot be followed"),
            ("windows", 1921, "it is a link that cannot be followed"),
            ("linux", 1, "permission was denied"),
            ("macos", 13, "permission was denied"),
            ("linux", 16, "it is in use"),
            ("macos", 28, "the disk is full"),
            ("linux", 30, "the disk is read-only"),
            ("linux", 36, "the name is too long"),
            ("macos", 63, "the name is too long"),
            ("linux", 39, "the folder is not empty"),
            ("macos", 66, "the folder is not empty"),
        ] {
            assert_eq!(code_words(system, code), Some(words), "{system} {code}");
        }
        // The same number means something else on the other systems.
        for (system, code) in [("macos", 36), ("macos", 39), ("linux", 66), ("windows", 28)] {
            assert_eq!(code_words(system, code), None, "{system} {code}");
        }
        // This system's own number for a full disk is read from the error.
        let full = if cfg!(windows) { 112 } else { 28 };
        let e = io::Error::from_raw_os_error(full);
        assert_eq!(io_text(&e), "the disk is full");
        // Any other code is put in the system's own words, never as a dump.
        let other = io_text(&io::Error::from_raw_os_error(1117));
        assert!(other.contains("os error 1117"), "{other}");
    }

    #[test]
    fn every_kind_of_error_has_words_and_none_is_empty() {
        for (kind, words) in [
            (io::ErrorKind::PermissionDenied, "permission was denied"),
            (
                io::ErrorKind::AlreadyExists,
                "something with that name already exists",
            ),
            (
                io::ErrorKind::InvalidInput,
                "the operating system rejected the request",
            ),
            (
                io::ErrorKind::InvalidData,
                "the operating system rejected the request",
            ),
            (io::ErrorKind::UnexpectedEof, "the file ended unexpectedly"),
            (io::ErrorKind::OutOfMemory, "there was not enough memory"),
        ] {
            assert_eq!(io_text(&io::Error::from(kind)), words);
        }
        assert_eq!(io_text(&io::Error::other("")), "an unknown error happened");
        assert_eq!(lower_first(""), "");
    }

    #[test]
    fn a_time_before_1970_is_still_a_date() {
        let t = UNIX_EPOCH - std::time::Duration::from_secs(1);
        assert_eq!(utc(Some(t)), "1969-12-31T23:59:59Z");
        assert_eq!(nanos(t), None);
        assert_eq!(utc(None), "unknown");
    }

    #[test]
    fn what_only_looks_like_the_start_of_an_escape_is_cut_as_plain_text() {
        assert_eq!(cut_shown_end("\\u{zz}abc", 4).0, "\\u{…");
        assert_eq!(cut_shown_end("\\u{202E}abc", 4).0, "…");
        // With room for nothing but the note, neither end is kept.
        let long = "a".repeat(200);
        assert_eq!(
            shorten_shown(&long, 10),
            "… (shortened: 200 characters in full)"
        );
        assert_eq!(cut_middle(&long, 10), " (… 200 characters left out …) ");
    }
}

#[cfg(test)]
mod last_tests {
    use super::*;

    #[test]
    fn what_only_looks_like_an_escape_is_cut_like_any_text() {
        // A whole escape is never split; `\u{zz}` is no escape.
        for no_escape in [r"\u{zz}", r"\u{}"] {
            let out = cut_middle(&no_escape.repeat(100), 120);
            assert!(out.chars().count() <= 120, "{out}");
            assert!(out.contains("characters left out"), "{out}");
        }
        let text = r"\u{202e}".repeat(100);
        let out = cut_middle(&text, 120);
        let (head, rest) = out.split_once(" (").unwrap();
        let tail = rest.rsplit_once(") ").unwrap().1;
        for part in [head, tail] {
            assert_eq!(part.replace(r"\u{202e}", ""), "", "{out}");
        }
    }
}
