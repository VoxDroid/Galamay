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

/// Quotes an untrusted string for a message: control and direction-changing
/// characters are shown as visible escapes such as `\u{202E}`, and the result
/// is cut to `max` characters.
pub(crate) fn quote(s: &str, max: usize) -> String {
    let mut out = String::new();
    for (count, c) in s.chars().enumerate() {
        if count >= max {
            out.push('…');
            break;
        }
        if is_hidden_char(c) {
            out.push_str(&format!("\\u{{{:X}}}", c as u32));
        } else {
            out.push(c);
        }
    }
    out
}

/// Escapes control and direction-changing characters in a name.
pub(crate) fn escape_name(s: &str) -> String {
    quote(s, usize::MAX)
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
