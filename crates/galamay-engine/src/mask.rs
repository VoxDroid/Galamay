//! Masking of values that look like secrets in the text of a result (section
//! 5, "Masked values").
//!
//! The AI reads results in a chat on a website, so a key or a password in a
//! file or in a command's output should not travel there. The journal and
//! the desktop app keep the real text; only what is typed into the chat is
//! masked. This is best effort by shape: it knows the rules below and
//! misses any secret that has another shape.
//!
//! The rules (each is named and tested):
//!
//! 1. `Rule::PrivateKey`: a block from `-----BEGIN ... PRIVATE KEY-----` to
//!    the matching `-----END ... PRIVATE KEY-----`. The body is replaced; the
//!    two marker lines stay. A block with no end is masked to the end of the
//!    text.
//! 2. `Rule::Token`: the shapes of AWS access key ids, GitHub tokens,
//!    OpenAI style keys, Slack tokens, Google API keys, GitLab tokens and
//!    JSON web tokens.
//! 3. `Rule::Assignment`: `NAME=value`, `NAME: value` and `"NAME": "value"`
//!    where the name holds a word such as `PASSWORD` or `TOKEN` and the value
//!    is at least 8 characters and not plainly a placeholder.
//! 4. `Rule::UrlPassword`: `scheme://user:password@host`.
//!
//! Every scanner is written by hand, makes one forward pass (or a few) over
//! the text and never backtracks, so the time is linear in the text however
//! hostile it is. None of them indexes outside the text: all cuts are made at
//! ASCII bytes, so they are character boundaries.

use galamay_node::MASK_TEXT;

/// The rules, named so tests and the docs can refer to them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rule {
    PrivateKey,
    Token,
    Assignment,
    UrlPassword,
}

/// A part of the text to replace.
type Span = (usize, usize);

/// The least number of characters a value of [`Rule::Assignment`] has to
/// have to be masked, placeholders aside.
const MIN_VALUE_CHARS: usize = 8;

/// Words that make a name one that holds a secret, compared with `-` and `.`
/// read as `_` and case ignored.
const NAME_WORDS: [&str; 14] = [
    "SECRET",
    "TOKEN",
    "PASSWORD",
    "PASSWD",
    "PWD",
    "API_KEY",
    "APIKEY",
    "ACCESS_KEY",
    "PRIVATE_KEY",
    "CLIENT_SECRET",
    "AUTH",
    "CREDENTIAL",
    "CONNECTION_STRING",
    "DATABASE_URL",
];

/// Masks the text. Returns the masked text and how many values were
/// masked; with none masked the text is returned as it was.
pub(crate) fn mask(text: &str) -> (String, usize) {
    let mut spans: Vec<Span> = Vec::new();
    for rule in [
        Rule::PrivateKey,
        Rule::Token,
        Rule::Assignment,
        Rule::UrlPassword,
    ] {
        spans.extend(find(rule, text));
    }
    if spans.is_empty() {
        return (text.to_owned(), 0);
    }
    spans.sort_unstable();
    // Overlapping and touching spans are one value.
    let mut merged: Vec<Span> = Vec::with_capacity(spans.len());
    for (a, b) in spans {
        match merged.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => merged.push((a, b)),
        }
    }
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for &(a, b) in &merged {
        out.push_str(&text[at..a]);
        out.push_str(MASK_TEXT);
        at = b;
    }
    out.push_str(&text[at..]);
    (out, merged.len())
}

/// The spans one rule finds.
pub(crate) fn find(rule: Rule, text: &str) -> Vec<Span> {
    match rule {
        Rule::PrivateKey => private_keys(text),
        Rule::Token => tokens(text),
        Rule::Assignment => assignments(text),
        Rule::UrlPassword => url_passwords(text),
    }
}

/// The line added to a result in which something was masked. `file`: the
/// result is about a file, so it adds that the file on disk is unchanged;
/// command output, tool server results and git leave that sentence out.
pub(crate) fn notice(count: usize, file: bool) -> String {
    let tail = if file {
        " The file on disk is unchanged."
    } else {
        ""
    };
    if count == 1 {
        format!("Galamay masked 1 value that looks like a secret.{tail}")
    } else {
        format!("Galamay masked {count} values that look like secrets.{tail}")
    }
}

/// Room kept for the "characters were left out" line of a cut text.
const CUT_NOTE_ROOM: usize = 80;

/// Masks `text` for the chat. With something masked, gives the masked text
/// and, as its last line, [`notice`]; the whole is at most `limit`
/// characters, so the later cut at that limit never takes the notice away:
/// a text that is too long is cut here first, leaving room for the notice,
/// and says how much was left out as the later cut would. `None`: nothing
/// was masked.
pub(crate) fn mask_for_chat(text: &str, file: bool, limit: usize) -> Option<String> {
    let (masked, n) = mask(text);
    if n == 0 {
        return None;
    }
    let notice = notice(n, file);
    let notice_chars = notice.chars().count();
    let total = masked.chars().count();
    if total + 1 + notice_chars <= limit {
        return Some(format!("{masked}\n{notice}"));
    }
    let keep = limit.saturating_sub(notice_chars + 1 + CUT_NOTE_ROOM);
    let kept: String = masked.chars().take(keep).collect();
    let left_out = total - kept.chars().count();
    Some(format!(
        "{kept}\n(… {left_out} more characters were left out.)\n{notice}"
    ))
}

// ---- rule 1: private key blocks ----

const BEGIN: &str = "-----BEGIN ";
const END: &str = "-----END ";

/// Whether a marker that starts at `at` (just after `-----BEGIN ` or
/// `-----END `) names a private key; gives the index just after its closing
/// dashes. The label before `PRIVATE KEY` is a few words (`RSA `, `EC `), so
/// at most 64 bytes are looked at: a marker costs a fixed amount however long
/// the text after it is.
fn key_marker_end(text: &str, at: usize) -> Option<usize> {
    let b = text.as_bytes();
    let limit = (at + 64).min(b.len());
    let mut i = at;
    while i < limit && (b[i].is_ascii_uppercase() || b[i].is_ascii_digit() || b[i] == b' ') {
        i += 1;
    }
    let named = text[at..i].ends_with("PRIVATE KEY");
    (named && b[i..].starts_with(b"-----")).then_some(i + 5)
}

fn private_keys(text: &str) -> Vec<Span> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(rel) = text[from..].find(BEGIN) {
        let begin = from + rel;
        let after_begin = begin + BEGIN.len();
        let Some(header_end) = key_marker_end(text, after_begin) else {
            from = after_begin;
            continue;
        };
        // The body starts after the line break that ends the BEGIN line.
        let body_start = skip_space(text, header_end);
        // Find the matching END line; others (a certificate) are skipped.
        let mut search = body_start;
        let mut end_marker = None;
        while let Some(rel) = text[search..].find(END) {
            let e = search + rel;
            if let Some(close) = key_marker_end(text, e + END.len()) {
                end_marker = Some((e, close));
                break;
            }
            search = e + END.len();
        }
        match end_marker {
            Some((e, close)) => {
                let body_end = trim_space_back(text, body_start, e);
                if body_start < body_end {
                    out.push((body_start, body_end));
                }
                from = close;
            }
            None => {
                // No end: everything after the header may be the key.
                let body_end = trim_space_back(text, body_start, text.len());
                if body_start < body_end {
                    out.push((body_start, body_end));
                }
                break;
            }
        }
    }
    out
}

/// The index of the first byte at or after `from` that is not a space or a
/// line break.
fn skip_space(text: &str, from: usize) -> usize {
    let b = text.as_bytes();
    let mut i = from;
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\r' | b'\n') {
        i += 1;
    }
    i
}

/// The index just after the last byte before `to` (and not before `from`)
/// that is not a space or a line break.
fn trim_space_back(text: &str, from: usize, to: usize) -> usize {
    let b = text.as_bytes();
    let mut i = to;
    while i > from && matches!(b[i - 1], b' ' | b'\t' | b'\r' | b'\n') {
        i -= 1;
    }
    i
}

// ---- rule 2: token shapes ----

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_dash_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_'
}

fn is_slack(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-'
}

/// How many bytes from `from` satisfy `class`.
fn run(b: &[u8], from: usize, class: fn(u8) -> bool) -> usize {
    b[from..].iter().take_while(|&&c| class(c)).count()
}

/// The end of a token that starts with `prefix` at `i`, when at least
/// `least` bytes of `class` follow (all of them are part of the token); or
/// exactly `least` when `exact`.
fn shaped(
    b: &[u8],
    i: usize,
    prefix: &[u8],
    class: fn(u8) -> bool,
    least: usize,
    exact: bool,
) -> Option<usize> {
    if !b[i..].starts_with(prefix) {
        return None;
    }
    let start = i + prefix.len();
    let n = run(b, start, class);
    if n < least {
        return None;
    }
    Some(start + if exact { least } else { n })
}

fn is_upper_digit(c: u8) -> bool {
    c.is_ascii_uppercase() || c.is_ascii_digit()
}

fn tokens(text: &str) -> Vec<Span> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    // A failed JSON web token attempt fails the same way for every start
    // inside the run it scanned, so those starts are not tried again.
    let mut jwt_skip_to = 0;
    let mut i = 0;
    while i < b.len() {
        let end = match b[i] {
            b'A' => shaped(b, i, b"AKIA", is_upper_digit, 16, true)
                .or_else(|| shaped(b, i, b"ASIA", is_upper_digit, 16, true))
                .or_else(|| shaped(b, i, b"AIza", is_dash_word, 35, true)),
            b'g' => ["ghp_", "gho_", "ghu_", "ghs_", "ghr_"]
                .iter()
                .find_map(|p| shaped(b, i, p.as_bytes(), is_word, 36, false))
                .or_else(|| shaped(b, i, b"github_pat_", is_word, 60, false))
                .or_else(|| shaped(b, i, b"glpat-", is_dash_word, 20, false)),
            b's' => shaped(b, i, b"sk-", is_dash_word, 20, false),
            b'x' => ["xoxb-", "xoxp-", "xoxa-", "xoxr-", "xoxs-"]
                .iter()
                .find_map(|p| shaped(b, i, p.as_bytes(), is_slack, 10, false)),
            b'e' if i >= jwt_skip_to => {
                let (end, scanned_to) = jwt(b, i);
                if end.is_none() {
                    jwt_skip_to = scanned_to;
                }
                end
            }
            _ => None,
        };
        match end {
            Some(e) => {
                out.push((i, e));
                i = e;
            }
            None => i += 1,
        }
    }
    out
}

/// A JSON web token starting at `i`: `eyJ` and three parts of base64url
/// characters, each at least 10 characters (`eyJ` counts), joined by dots.
/// Gives the end of the token, and how far the first part reached.
fn jwt(b: &[u8], i: usize) -> (Option<usize>, usize) {
    if !b[i..].starts_with(b"eyJ") {
        return (None, 0);
    }
    let first = i + run(b, i, is_dash_word);
    let parts_ok = |from: usize| -> Option<usize> {
        let n = run(b, from, is_dash_word);
        (n >= 10).then_some(from + n)
    };
    if first - i < 10 || b.get(first) != Some(&b'.') {
        return (None, first);
    }
    let Some(second) = parts_ok(first + 1) else {
        return (None, first);
    };
    if b.get(second) != Some(&b'.') {
        return (None, first);
    }
    match parts_ok(second + 1) {
        Some(third) => (Some(third), first),
        None => (None, first),
    }
}

// ---- rule 3: assignments ----

fn is_name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.')
}

fn name_holds_word(name: &[u8]) -> bool {
    let norm: String = name
        .iter()
        .map(|&c| match c {
            b'-' | b'.' => '_',
            c => c.to_ascii_uppercase() as char,
        })
        .collect();
    NAME_WORDS.iter().any(|w| norm.contains(w))
}

/// Whether a value is plainly not a secret.
fn placeholder(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "changeme" | "example" | "true" | "false" | "null" | "none" | "empty"
    ) || lower.starts_with("xxx")
        || (lower.starts_with('<') && lower.ends_with('>'))
        || (lower.starts_with("${") && lower.ends_with('}'))
        || (lower.starts_with("$(") && lower.ends_with(')'))
        || (lower.len() >= 2 && lower.starts_with('%') && lower.ends_with('%'))
        || value == MASK_TEXT
}

fn assignments(text: &str) -> Vec<Span> {
    let mut out = Vec::new();
    let mut line_start = 0;
    for line in text.split('\n') {
        assignments_in_line(text, line_start, line.len(), &mut out);
        line_start += line.len() + 1;
    }
    out
}

fn assignments_in_line(text: &str, start: usize, len: usize, out: &mut Vec<Span>) {
    let b = text.as_bytes();
    let end = start + len;
    let mut i = start;
    while i < end {
        if !is_name_byte(b[i]) {
            i += 1;
            continue;
        }
        let name_start = i;
        while i < end && is_name_byte(b[i]) {
            i += 1;
        }
        let name_end = i;
        // An optional closing quote, then spaces, then `=` or `:`.
        let mut j = name_end;
        if j < end && matches!(b[j], b'"' | b'\'') {
            j += 1;
        }
        while j < end && matches!(b[j], b' ' | b'\t') {
            j += 1;
        }
        if j >= end || !matches!(b[j], b'=' | b':') {
            continue;
        }
        if b[j] == b':' && b[j + 1..end].starts_with(b"//") {
            continue;
        }
        if !name_holds_word(&b[name_start..name_end]) {
            continue;
        }
        j += 1;
        // `==` is a comparison, not an assignment.
        if b[j - 1] == b'=' && j < end && b[j] == b'=' {
            continue;
        }
        while j < end && matches!(b[j], b' ' | b'\t') {
            j += 1;
        }
        if j >= end {
            continue;
        }
        let (value_start, value_end) = if matches!(b[j], b'"' | b'\'') {
            let quote = b[j];
            let from = j + 1;
            let close = b[from..end]
                .iter()
                .position(|&c| c == quote)
                .map_or(end, |p| from + p);
            (from, close)
        } else {
            let mut k = j;
            while k < end && !matches!(b[k], b' ' | b'\t' | b'\r' | b'&' | b'"' | b'\'') {
                k += 1;
            }
            // A trailing comma or semicolon belongs to the syntax around.
            while k > j && matches!(b[k - 1], b',' | b';') {
                k -= 1;
            }
            (j, k)
        };
        if value_end > value_start {
            let value = &text[value_start..value_end];
            if value.chars().count() >= MIN_VALUE_CHARS && !placeholder(value) {
                out.push((value_start, value_end));
            }
        }
        // Go on after the value; the next name cannot lie inside it.
        i = i.max(value_end);
    }
}

// ---- rule 4: passwords in URLs ----

fn url_passwords(text: &str) -> Vec<Span> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(rel) = text[from..].find("://") {
        let auth_start = from + rel + 3;
        let mut k = auth_start;
        while k < b.len()
            && !matches!(
                b[k],
                b'/' | b'?' | b'#' | b' ' | b'\t' | b'\r' | b'\n' | b'"' | b'\'' | b'<' | b'>'
            )
        {
            k += 1;
        }
        let auth = &b[auth_start..k];
        if let Some(at) = auth.iter().rposition(|&c| c == b'@') {
            let userinfo = &auth[..at];
            if let Some(colon) = userinfo.iter().position(|&c| c == b':') {
                let (s, e) = (auth_start + colon + 1, auth_start + at);
                if e > s && !placeholder(&text[s..e]) {
                    out.push((s, e));
                }
            }
        }
        from = k.max(auth_start);
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn masked(text: &str) -> (String, usize) {
        mask(text)
    }

    fn spans(rule: Rule, text: &str) -> Vec<&str> {
        find(rule, text)
            .into_iter()
            .map(|(a, b)| &text[a..b])
            .collect()
    }

    #[test]
    fn the_replacement_text_and_notice_are_exact() {
        assert_eq!(MASK_TEXT, "[masked by Galamay]");
        assert_eq!(
            notice(1, true),
            "Galamay masked 1 value that looks like a secret. The file on disk is unchanged."
        );
        assert_eq!(
            notice(3, true),
            "Galamay masked 3 values that look like secrets. The file on disk is unchanged."
        );
        assert_eq!(
            notice(1, false),
            "Galamay masked 1 value that looks like a secret."
        );
        assert_eq!(
            notice(2, false),
            "Galamay masked 2 values that look like secrets."
        );
    }

    #[test]
    fn text_without_secrets_comes_back_as_it_was() {
        let t = "fn main() {\n    println!(\"hello\");\n}\npassword: short\n";
        assert_eq!(masked(t), (t.to_owned(), 0));
        assert_eq!(masked(""), (String::new(), 0));
    }

    #[test]
    fn a_long_text_is_cut_with_room_kept_for_the_notice() {
        let text = format!("PASSWORD=abcdefgh1234\n{}", "line of text\n".repeat(2_000));
        let out = mask_for_chat(&text, true, 8_000).unwrap();
        assert!(out.chars().count() <= 8_000, "{}", out.chars().count());
        assert!(out.ends_with("The file on disk is unchanged."), "{out}");
        assert!(out.contains("PASSWORD=[masked by Galamay]"));
        assert!(out.contains("more characters were left out.)\nGalamay masked 1 value"));
        // A short text only gets the line.
        let out = mask_for_chat("TOKEN=abcdefgh1234", false, 8_000).unwrap();
        assert_eq!(
            out,
            "TOKEN=[masked by Galamay]\nGalamay masked 1 value that looks like a secret."
        );
        assert!(mask_for_chat("nothing", true, 8_000).is_none());
        // A text just over the limit with the line.
        for pad in 7_900..8_000 {
            let t = format!("TOKEN=abcdefgh1234 {}", "x".repeat(pad));
            let out = mask_for_chat(&t, true, 8_000).unwrap();
            assert!(out.chars().count() <= 8_000);
            assert!(out.ends_with("unchanged."));
        }
    }

    // rule 1

    #[test]
    fn a_private_key_body_is_masked_and_its_marker_lines_stay() {
        let t = "before\n-----BEGIN RSA PRIVATE KEY-----\nMIIEowIBAAKCAQEA\nabcdef==\n-----END RSA PRIVATE KEY-----\nafter\n";
        let (m, n) = masked(t);
        assert_eq!(n, 1);
        assert_eq!(
            m,
            "before\n-----BEGIN RSA PRIVATE KEY-----\n[masked by Galamay]\n-----END RSA PRIVATE KEY-----\nafter\n"
        );
        for kind in ["", "EC ", "OPENSSH ", "ENCRYPTED "] {
            let t =
                format!("-----BEGIN {kind}PRIVATE KEY-----\nAAAA\n-----END {kind}PRIVATE KEY-----");
            let (m, n) = masked(&t);
            assert_eq!(n, 1, "{kind}");
            assert!(!m.contains("AAAA"), "{kind}");
            assert!(m.contains(&format!("-----BEGIN {kind}PRIVATE KEY-----")));
        }
    }

    #[test]
    fn two_blocks_and_a_certificate_between_them() {
        let t = "-----BEGIN PRIVATE KEY-----\nONE1ONE1\n-----END PRIVATE KEY-----\n-----BEGIN CERTIFICATE-----\nCERTCERT\n-----END CERTIFICATE-----\n-----BEGIN EC PRIVATE KEY-----\nTWO2TWO2\n-----END EC PRIVATE KEY-----";
        let (m, n) = masked(t);
        assert_eq!(n, 2);
        assert!(m.contains("CERTCERT"), "a certificate is public");
        assert!(!m.contains("ONE1") && !m.contains("TWO2"));
    }

    #[test]
    fn a_key_block_with_no_end_is_masked_to_the_end() {
        let t = "x\n-----BEGIN PRIVATE KEY-----\nSECRETLINE1\nSECRETLINE2\n";
        let (m, n) = masked(t);
        assert_eq!(n, 1);
        assert_eq!(m, "x\n-----BEGIN PRIVATE KEY-----\n[masked by Galamay]\n");
        // A header with nothing after it masks nothing.
        assert_eq!(masked("-----BEGIN PRIVATE KEY-----").1, 0);
        // A BEGIN of something that is not a private key is left alone.
        assert_eq!(masked("-----BEGIN PUBLIC KEY-----\nabc\n").1, 0);
    }

    #[test]
    fn an_end_that_names_another_kind_does_not_close_a_block() {
        let t = "-----BEGIN PRIVATE KEY-----\nAAAA\n-----END CERTIFICATE-----\nBBBB\n-----END PRIVATE KEY-----\ntail";
        let (m, _) = masked(t);
        assert!(!m.contains("AAAA") && !m.contains("BBBB"));
        assert!(m.ends_with("-----END PRIVATE KEY-----\ntail"));
    }

    // rule 2

    #[test]
    fn token_shapes_are_found() {
        let cases = [
            "AKIAIOSFODNN7EXAMPLE",
            "ASIAIOSFODNN7EXAMPLE",
            "ghp_0123456789abcdefghijklmnopqrstuvwxyzAB",
            "gho_0123456789abcdefghijklmnopqrstuvwxyzAB",
            "ghu_0123456789abcdefghijklmnopqrstuvwxyzAB",
            "ghs_0123456789abcdefghijklmnopqrstuvwxyzAB",
            "ghr_0123456789abcdefghijklmnopqrstuvwxyzAB",
            "github_pat_11ABCDEFG0123456789_abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOP",
            "sk-abcdefghij0123456789",
            "sk-proj-abcdefghij_0123456789-xyz",
            "xoxb-1234567890-abcdef",
            "xoxp-1234567890-abcdef",
            "xoxa-1234567890-abcdef",
            "xoxr-1234567890-abcdef",
            "xoxs-1234567890-abcdef",
            "AIzaSyA-0123456789abcdefghijklmnopqrstu",
            "glpat-abcdefghij0123456789",
            "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dBjftJeZ4CVPmB92K27uhbUJU1p1r_wW1gFWFOEjXk",
        ];
        for c in cases {
            let t = format!("key {c} end");
            assert_eq!(spans(Rule::Token, &t), vec![c], "{c}");
            let (m, n) = masked(&t);
            assert_eq!((m.as_str(), n), ("key [masked by Galamay] end", 1), "{c}");
        }
    }

    #[test]
    fn near_misses_are_left_alone() {
        let cases = [
            "AKIAIOSFODNN7EXAMPL",
            "AKIAiosfodnn7example1",
            "ghp_short",
            "github_pat_short",
            "sk-short",
            "xoxb-123",
            "AIzaShort",
            "glpat-short",
            "eyJhbGci.eyJzdWIi.sig",
            "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0",
            "skills-and-tools",
        ];
        for c in cases {
            assert!(spans(Rule::Token, c).is_empty(), "{c}");
        }
    }

    #[test]
    fn a_longer_token_is_masked_whole() {
        let t = format!("ghp_{}", "a".repeat(80));
        assert_eq!(masked(&t), (MASK_TEXT.to_owned(), 1));
        let t = format!("x sk-{} y", "Ab1-_".repeat(30));
        assert_eq!(masked(&t).0, "x [masked by Galamay] y");
    }

    // rule 3

    #[test]
    fn assignments_in_three_forms() {
        let (m, n) = masked("DB_PASSWORD=hunter2hunter2\n");
        assert_eq!((m.as_str(), n), ("DB_PASSWORD=[masked by Galamay]\n", 1));
        let (m, n) = masked("client_secret: abcd1234efgh\n");
        assert_eq!((m.as_str(), n), ("client_secret: [masked by Galamay]\n", 1));
        let (m, n) = masked("{\"api_key\": \"abcd-1234-efgh\", \"name\": \"x\"}");
        assert_eq!(
            (m.as_str(), n),
            ("{\"api_key\": \"[masked by Galamay]\", \"name\": \"x\"}", 1)
        );
        let (m, _) = masked("password = 'correct horse battery'");
        assert_eq!(m, "password = '[masked by Galamay]'");
        let (m, _) = masked("curl -H \"X-Api-Key: abcdef123456\" url");
        assert!(!m.contains("abcdef123456"), "{m}");
    }

    #[test]
    fn every_name_word_counts_and_case_is_ignored() {
        for w in [
            "SECRET",
            "TOKEN",
            "PASSWORD",
            "PASSWD",
            "PWD",
            "API_KEY",
            "APIKEY",
            "ACCESS_KEY",
            "PRIVATE_KEY",
            "CLIENT_SECRET",
            "AUTH",
            "CREDENTIAL",
            "CONNECTION_STRING",
            "DATABASE_URL",
        ] {
            for name in [w.to_owned(), w.to_lowercase(), format!("my_{w}_x")] {
                let t = format!("{name}=abcdefgh12345678");
                assert_eq!(masked(&t).1, 1, "{name}");
            }
        }
        assert_eq!(masked("api-key: abcdefgh12345678").1, 1);
        assert_eq!(masked("USERNAME=abcdefgh12345678").1, 0);
    }

    #[test]
    fn short_and_placeholder_values_are_not_masked() {
        for v in [
            "short",
            "1234567",
            "changeme",
            "CHANGEME",
            "example",
            "xxxxxxxxxx",
            "XXXXXXXXXXXX",
            "<your-password-here>",
            "${DB_PASSWORD}",
            "$(cat /run/secret)",
            "%PASSWORD_VALUE%",
            "true",
            "false",
            "null",
            "none",
            "empty",
            "[masked by Galamay]",
        ] {
            let t = format!("PASSWORD={v}\nSECRET: {v}\n\"TOKEN\": \"{v}\"");
            assert_eq!(masked(&t), (t.clone(), 0), "{v}");
        }
        // Eight characters is enough.
        assert_eq!(masked("PASSWORD=12345678").1, 1);
    }

    #[test]
    fn an_assignment_stops_where_the_value_does() {
        let (m, n) = masked("https://x.test/?token=abcdefgh1234&page=2");
        assert_eq!(n, 1);
        assert_eq!(m, "https://x.test/?token=[masked by Galamay]&page=2");
        let (m, _) = masked("export SECRET=abcdefgh1234; echo done");
        assert_eq!(m, "export SECRET=[masked by Galamay]; echo done");
        // A comparison and a URL scheme are not assignments.
        assert_eq!(masked("if token == \"abcdefgh1234\" {").1, 0);
        assert_eq!(masked("auth://abcdefghijkl/x").1, 0);
        // A name with no value after it.
        assert_eq!(masked("PASSWORD=\nPASSWORD:").1, 0);
        // The value never runs onto the next line.
        let (m, _) = masked("PASSWORD=abcdefgh1234\nnext line here");
        assert_eq!(m, "PASSWORD=[masked by Galamay]\nnext line here");
    }

    #[test]
    fn non_ascii_text_is_cut_on_character_boundaries() {
        let (m, n) = masked("PASSWORD=pässwörd-ünïcode ok\nTOKEN: \"日本語のひみつの値です\" x");
        assert_eq!(n, 2);
        assert_eq!(
            m,
            "PASSWORD=[masked by Galamay] ok\nTOKEN: \"[masked by Galamay]\" x"
        );
        assert_eq!(masked("PASSWORD=äö").1, 0, "two characters are short");
    }

    // rule 4

    #[test]
    fn a_password_in_a_url_is_masked() {
        let (m, n) = masked("DATABASE at postgres://admin:s3cr3t-pw@db.local:5432/app?x=1 ok");
        assert_eq!(n, 1);
        assert_eq!(
            m,
            "DATABASE at postgres://admin:[masked by Galamay]@db.local:5432/app?x=1 ok"
        );
        // A user with no password, and no user at all.
        assert_eq!(masked("https://user@host.test/x").1, 0);
        assert_eq!(masked("https://host.test:8080/x").1, 0);
        // A password with an at sign in it: the last one ends it.
        let (m, _) = masked("ftp://u:p@ss:word@host/");
        assert_eq!(m, "ftp://u:[masked by Galamay]@host/");
        // Placeholders.
        assert_eq!(masked("postgres://user:${DB_PASS}@host/db").1, 0);
        assert_eq!(masked("postgres://user:<password>@host/db").1, 0);
        // Two URLs.
        assert_eq!(masked("a://u:pw1@h b://u:pw2@h").1, 2);
    }

    #[test]
    fn spans_that_overlap_count_once() {
        // A token inside an assignment: one value, not two.
        let t = "GITHUB_TOKEN=ghp_0123456789abcdefghijklmnopqrstuvwxyzAB";
        assert_eq!(
            masked(t),
            ("GITHUB_TOKEN=[masked by Galamay]".to_owned(), 1)
        );
        // A URL inside a connection string.
        let t = "DATABASE_URL=postgres://u:longpassword@h/db";
        assert_eq!(
            masked(t),
            ("DATABASE_URL=[masked by Galamay]".to_owned(), 1)
        );
        // Masking what is already masked changes nothing.
        let (m, _) = masked("PASSWORD=abcdefgh1234");
        assert_eq!(masked(&m), (m.clone(), 0));
    }

    // never panics, always linear

    fn lcg(seed: &mut u64) -> u64 {
        *seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        *seed >> 33
    }

    #[test]
    fn random_text_never_panics_and_is_cut_on_boundaries() {
        let pieces = [
            "-----BEGIN ",
            "PRIVATE KEY-----",
            "-----END ",
            "RSA ",
            "\n",
            "\r\n",
            "AKIA",
            "ghp_",
            "github_pat_",
            "sk-",
            "xoxb-",
            "AIza",
            "glpat-",
            "eyJ",
            ".",
            "=",
            ":",
            "\"",
            "'",
            "PASSWORD",
            "token",
            "://",
            "@",
            "a",
            "Z",
            "9",
            "-",
            "_",
            " ",
            "é",
            "日",
            "${",
            "}",
            "<",
            ">",
            "%",
            "xxx",
            "&",
            ",",
            ";",
        ];
        let mut seed = 7;
        for _ in 0..3000 {
            let n = (lcg(&mut seed) % 60) as usize;
            let t: String = (0..n)
                .map(|_| pieces[(lcg(&mut seed) as usize) % pieces.len()])
                .collect();
            let (m, k) = mask(&t);
            if k == 0 {
                assert_eq!(m, t);
            }
            assert!(m.matches(MASK_TEXT).count() >= k);
        }
        // Random characters too, including the odd ones.
        for _ in 0..500 {
            let n = (lcg(&mut seed) % 200) as usize;
            let t: String = (0..n)
                .map(|_| char::from_u32((lcg(&mut seed) % 0x3000) as u32).unwrap_or('?'))
                .collect();
            let _ = mask(&t);
        }
    }

    #[test]
    fn hostile_text_of_a_mebibyte_takes_linear_time() {
        let mib = 1024 * 1024;
        let cases: Vec<(&str, String)> = vec![
            ("one letter", "a".repeat(mib)),
            ("dashes", "-".repeat(mib)),
            (
                "begin markers",
                "-----BEGIN PRIVATE KEY-----".repeat(mib / 27),
            ),
            (
                "unterminated block",
                format!("-----BEGIN PRIVATE KEY-----\n{}", "A".repeat(mib)),
            ),
            (
                "begin of other things",
                "-----BEGIN X-----\n".repeat(mib / 18),
            ),
            (
                "begin of other things, one line",
                "-----BEGIN X-----".repeat(mib / 16),
            ),
            ("end markers", "-----END PRIVATE KEY-----".repeat(mib / 25)),
            ("jwt starts", "eyJ".repeat(mib / 3)),
            (
                "jwt starts and dots",
                "eyJeyJeyJeyJeyJeyJ.".repeat(mib / 20),
            ),
            ("token prefix", "ghp_".repeat(mib / 4)),
            (
                "near token",
                format!("ghp_{}", "a".repeat(30)).repeat(mib / 34),
            ),
            ("sk dashes", "sk-".repeat(mib / 3)),
            ("names", "password".repeat(mib / 8)),
            ("names with equals", "password=".repeat(mib / 9)),
            ("quotes", "password=\"".repeat(mib / 10)),
            ("colons", "token:".repeat(mib / 6)),
            ("urls", "a://".repeat(mib / 4)),
            ("urls with at", "a://:@".repeat(mib / 6)),
            ("at signs", format!("x://{}", "@".repeat(mib))),
            ("one line", format!("PASSWORD={}", "z".repeat(mib))),
            ("many lines", "k=v\n".repeat(mib / 4)),
            ("spaces", " ".repeat(mib)),
        ];
        for (name, t) in cases {
            let start = Instant::now();
            let _ = mask(&t);
            let took = start.elapsed();
            assert!(
                took < Duration::from_secs(5),
                "{name}: {took:?} for {} bytes",
                t.len()
            );
        }
    }
}

#[cfg(test)]
mod rest_tests;
