//! A web page as readable text: the title, the headings, lists, tables and
//! paragraphs as lines, and every link kept as `[text](address)`.
//!
//! It is a forgiving reader, not a browser: it makes one pass over the
//! bytes, never backtracks, and skips what a reader never sees (scripts,
//! styles, templates, frames, hidden parts). Its time and memory are linear
//! in the page whatever the page holds, and the text it makes is cut at
//! [`MAX_TEXT_CHARS`].

use url::Url;

/// Most characters of text one page gives.
pub(crate) const MAX_TEXT_CHARS: usize = 400_000;
/// A tag longer than this is not a tag.
const MAX_TAG_BYTES: usize = 65_536;

/// What a page came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PageText {
    /// The page's title, when it has one.
    pub title: Option<String>,
    /// The text.
    pub body: String,
    /// Whether the text was cut at [`MAX_TEXT_CHARS`].
    pub cut: bool,
}

/// Elements whose content is not text for a reader.
const SKIPPED: [&str; 10] = [
    "script", "style", "template", "svg", "iframe", "noscript", "canvas", "object", "select",
    "math",
];
/// Elements that `/>` ends at once; on every other one it means nothing.
const FOREIGN: [&str; 2] = ["svg", "math"];
/// Elements with no content and no closing tag.
const VOID: [&str; 14] = [
    "br", "hr", "img", "input", "meta", "link", "area", "base", "col", "embed", "param", "source",
    "track", "wbr",
];
/// Elements that start a new paragraph.
const BLOCKS: [&str; 24] = [
    "p",
    "div",
    "section",
    "article",
    "aside",
    "header",
    "footer",
    "main",
    "nav",
    "form",
    "table",
    "ul",
    "ol",
    "dl",
    "figure",
    "figcaption",
    "details",
    "summary",
    "address",
    "fieldset",
    "caption",
    "tbody",
    "thead",
    "tfoot",
];

struct Reader<'a> {
    html: &'a str,
    base: &'a Url,
    out: String,
    chars: usize,
    cut: bool,
    title: Option<String>,
    /// Open `<pre>` elements: whitespace is kept inside.
    pre: u32,
    /// Nothing came yet after the last `<pre>`: a line break here is no text.
    pre_opened: bool,
    /// The open lists: ordered or not, and how many items so far.
    lists: Vec<(bool, u32)>,
    /// The link being read: its address and its text so far.
    link: Option<(String, String)>,
    /// A space is due before the next word.
    space: bool,
    /// Open `<td>`/`<th>` cells in this row.
    cells: u32,
    /// Bytes looked at for tags that did not end: a page that is mostly
    /// such tags is read as text once this is used up, so the time stays
    /// linear.
    scanned: usize,
}

/// Reads a page as text. `base` is the page's address, for links written
/// relative to it.
pub(crate) fn to_text(html: &str, base: &Url) -> PageText {
    let mut r = Reader {
        html,
        base,
        out: String::new(),
        chars: 0,
        cut: false,
        title: None,
        pre: 0,
        pre_opened: false,
        lists: Vec::new(),
        link: None,
        space: false,
        cells: 0,
        scanned: 0,
    };
    r.run();
    r.finish()
}

fn is_name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b':' || b == b'_'
}

/// Whether the bytes of `h` at `i` are `</name` or `<name` (as `open`),
/// ending the name there, letter case ignored.
fn tag_at(h: &[u8], i: usize, name: &str, closing: bool) -> bool {
    let mut j = i + 1;
    if closing {
        if h.get(j) != Some(&b'/') {
            return false;
        }
        j += 1;
    }
    let n = name.as_bytes();
    if h.len() < j + n.len() || !h[j..j + n.len()].eq_ignore_ascii_case(n) {
        return false;
    }
    !matches!(h.get(j + n.len()), Some(b) if is_name_byte(*b))
}

impl Reader<'_> {
    fn run(&mut self) {
        let h = self.html.as_bytes();
        let mut i = 0;
        while i < h.len() && !self.cut {
            let Some(rel) = memchr(b'<', &h[i..]) else {
                self.text(&self.html[i..]);
                break;
            };
            if rel > 0 {
                self.text(&self.html[i..i + rel]);
            }
            i += rel;
            i = self.markup(i);
        }
        self.close_link();
    }

    /// Handles what starts with `<` at `i`; returns where to go on.
    fn markup(&mut self, i: usize) -> usize {
        let h = self.html.as_bytes();
        match h.get(i + 1) {
            Some(b'!') => {
                if h[i..].starts_with(b"<!--") {
                    return find(h, i + 4, b"-->").map_or(h.len(), |e| e + 3);
                }
                find(h, i + 2, b">").map_or(h.len(), |e| e + 1)
            }
            Some(b'?') => find(h, i + 2, b">").map_or(h.len(), |e| e + 1),
            Some(b'/') if matches!(h.get(i + 2), Some(b) if b.is_ascii_alphabetic()) => {
                let (name, end) = self.tag_name(i + 2);
                let after = find(h, end, b">").map_or(h.len(), |e| e + 1);
                self.close(&name);
                after
            }
            Some(b) if b.is_ascii_alphabetic() => {
                let (name, end) = self.tag_name(i + 1);
                if self.scanned > 16 * h.len() + 1_000_000 {
                    self.text("<");
                    return i + 1;
                }
                let Some((attrs, after)) = self.attributes(end) else {
                    // Not a tag after all.
                    self.text("<");
                    return i + 1;
                };
                self.open(&name, &attrs, after)
            }
            _ => {
                self.text("<");
                i + 1
            }
        }
    }

    fn tag_name(&self, from: usize) -> (String, usize) {
        let h = self.html.as_bytes();
        let mut end = from;
        while end < h.len() && is_name_byte(h[end]) {
            end += 1;
        }
        (self.html[from..end].to_ascii_lowercase(), end)
    }

    /// The attributes from `from` to the `>` that ends the tag: a list of
    /// name and value, and where the tag ends. Quotes keep a `>` inside.
    fn attributes(&mut self, from: usize) -> Option<(Vec<(String, String)>, usize)> {
        let found = read_attributes(self.html, from);
        let end = found.as_ref().map_or(from + MAX_TAG_BYTES, |(_, e)| *e);
        self.scanned += end.min(self.html.len()).saturating_sub(from);
        found
    }

    /// Handles an opening tag; returns where to go on.
    fn open(&mut self, name: &str, attrs: &[(String, String)], after: usize) -> usize {
        let h = self.html.as_bytes();
        let attr = |n: &str| attrs.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str());
        if name == "title" {
            let end = find_close(h, after, "title");
            let t = decode(&self.html[after..end.0]);
            let t = collapse(&t);
            if self.title.is_none() && !t.is_empty() {
                self.title = Some(t);
            }
            return end.1;
        }
        if name == "textarea" {
            return find_close(h, after, "textarea").1;
        }
        let hidden = attr("hidden").is_some()
            || attr("aria-hidden") == Some("true")
            || attr("style").is_some_and(|s| {
                let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
                let s = s.to_ascii_lowercase();
                s.contains("display:none") || s.contains("visibility:hidden")
            });
        if FOREIGN.contains(&name) && self.html[..after].ends_with("/>") {
            return after;
        }
        if SKIPPED.contains(&name) || (hidden && !VOID.contains(&name)) {
            // Raw-text elements hold no tags; the rest may nest.
            let raw = matches!(name, "script" | "style" | "template");
            return if raw {
                find_close(h, after, name).1
            } else {
                skip_element(h, after, name)
            };
        }
        match name {
            "br" => self.newline(1),
            "hr" => {
                self.newline(2);
                self.text("---");
                self.newline(2);
            }
            "img" => {
                if let Some(alt) = attr("alt").map(collapse).filter(|a| !a.is_empty()) {
                    self.text(&format!("[image: {alt}]"));
                }
            }
            "a" => {
                self.close_link();
                if self.space {
                    self.put(" ");
                    self.space = false;
                }
                if let Some(href) = attr("href").and_then(|v| self.resolve(v)) {
                    self.link = Some((href, String::new()));
                }
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.newline(2);
                let level = usize::from(name.as_bytes()[1] - b'0');
                self.text(&format!("{} ", "#".repeat(level)));
            }
            "pre" => {
                self.newline(2);
                self.pre += 1;
                self.pre_opened = true;
            }
            "blockquote" => {
                self.newline(2);
                self.text("> ");
            }
            "ul" | "ol" => {
                self.newline(2);
                self.lists.push((name == "ol", 0));
            }
            "li" => {
                self.newline(1);
                let depth = self.lists.len().saturating_sub(1);
                self.push_raw(&"  ".repeat(depth.min(6)));
                match self.lists.last_mut() {
                    Some((true, n)) => {
                        *n += 1;
                        let marker = format!("{n}. ");
                        self.push_raw(&marker);
                    }
                    _ => self.push_raw("- "),
                }
            }
            "dt" | "dd" | "tr" => {
                self.newline(1);
                self.cells = 0;
            }
            "td" | "th" => {
                if self.cells > 0 {
                    self.text(" | ");
                }
                self.cells += 1;
            }
            _ if BLOCKS.contains(&name) => self.newline(2),
            _ => {}
        }
        after
    }

    fn close(&mut self, name: &str) {
        match name {
            "a" => self.close_link(),
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "blockquote" => self.newline(2),
            "pre" => {
                self.pre = self.pre.saturating_sub(1);
                self.newline(2);
            }
            "ul" | "ol" => {
                self.lists.pop();
                self.newline(2);
            }
            "li" | "dt" | "dd" | "tr" => self.newline(1),
            _ if BLOCKS.contains(&name) => self.newline(2),
            _ => {}
        }
    }

    /// An address from a link, in full, when it is one a reader can use.
    fn resolve(&self, href: &str) -> Option<String> {
        let href = href.trim();
        if href.is_empty() || href.starts_with('#') {
            return None;
        }
        let u = self.base.join(href).ok()?;
        match u.scheme() {
            "http" | "https" | "mailto" => Some(u.to_string()),
            _ => None,
        }
    }

    fn close_link(&mut self) {
        if let Some((href, text)) = self.link.take() {
            if text.ends_with(char::is_whitespace) {
                self.space = true;
            }
            let text = text.trim();
            let label = if text.is_empty() { "link" } else { text };
            let piece = format!("[{label}]({href})");
            self.put(&piece);
        }
    }

    /// Text from the page: whitespace collapsed, entities decoded.
    fn text(&mut self, raw: &str) {
        if raw.is_empty() {
            return;
        }
        let decoded = decode(raw);
        if self.pre > 0 && self.link.is_none() {
            let s: String = decoded.chars().filter(|c| *c != '\r').collect();
            let first = std::mem::take(&mut self.pre_opened);
            let s = s.strip_prefix('\n').filter(|_| first).unwrap_or(&s);
            self.push_raw(s);
            return;
        }
        if decoded.starts_with(char::is_whitespace) {
            self.space = true;
        }
        for (n, word) in decoded.split_whitespace().enumerate() {
            if n > 0 {
                self.space = true;
            }
            if self.space {
                self.put(" ");
                self.space = false;
            }
            self.put(word);
        }
        if decoded.ends_with(char::is_whitespace) {
            self.space = true;
        }
    }

    /// Adds `s` to the link being read, or to the text.
    fn put(&mut self, s: &str) {
        if let Some((_, t)) = &mut self.link {
            // A link's label is short; the rest of a long one is dropped.
            if t.len() < 400 {
                t.push_str(s);
            }
            return;
        }
        // A space is not the first thing on a line.
        if s == " " && (self.out.is_empty() || self.out.ends_with('\n')) {
            return;
        }
        self.push_raw(s);
    }

    fn push_raw(&mut self, s: &str) {
        if self.cut {
            return;
        }
        let n = s.chars().count();
        if self.chars + n > MAX_TEXT_CHARS {
            let room = MAX_TEXT_CHARS - self.chars;
            self.out.extend(s.chars().take(room));
            self.chars = MAX_TEXT_CHARS;
            self.cut = true;
            return;
        }
        self.out.push_str(s);
        self.chars += n;
    }

    /// Ends the line, and makes a blank line first when `n` is 2.
    fn newline(&mut self, n: usize) {
        self.close_link();
        self.space = false;
        let trimmed = self.out.trim_end_matches([' ', '\t']).len();
        self.chars -= self.out[trimmed..].chars().count();
        self.out.truncate(trimmed);
        if self.out.is_empty() {
            return;
        }
        let have = self.out.bytes().rev().take_while(|b| *b == b'\n').count();
        for _ in have..n {
            self.push_raw("\n");
        }
    }

    fn finish(mut self) -> PageText {
        self.close_link();
        let mut body = String::with_capacity(self.out.len());
        let mut blank = 0;
        for line in self.out.lines() {
            let line = line.trim_end();
            if line.is_empty() {
                blank += 1;
                if blank <= 1 && !body.is_empty() {
                    body.push('\n');
                }
            } else {
                blank = 0;
                body.push_str(line);
                body.push('\n');
            }
        }
        PageText {
            title: self.title,
            body: body.trim().to_owned(),
            cut: self.cut,
        }
    }
}

fn read_attributes(html: &str, from: usize) -> Option<(Vec<(String, String)>, usize)> {
    let h = html.as_bytes();
    let mut limit = h.len().min(from + MAX_TAG_BYTES);
    // A tag cut off at the limit never splits a character.
    while !html.is_char_boundary(limit) {
        limit -= 1;
    }
    let mut i = from;
    let mut attrs = Vec::new();
    while i < limit {
        match h[i] {
            b'>' => return Some((attrs, i + 1)),
            b if b.is_ascii_whitespace() || b == b'/' => i += 1,
            _ => {
                let start = i;
                while i < limit
                    && !h[i].is_ascii_whitespace()
                    && !matches!(h[i], b'=' | b'>' | b'/')
                {
                    i += 1;
                }
                let name = html[start..i].to_ascii_lowercase();
                while i < limit && h[i].is_ascii_whitespace() {
                    i += 1;
                }
                let mut value = String::new();
                if i < limit && h[i] == b'=' {
                    i += 1;
                    while i < limit && h[i].is_ascii_whitespace() {
                        i += 1;
                    }
                    if i < limit && (h[i] == b'"' || h[i] == b'\'') {
                        let q = h[i];
                        let vs = i + 1;
                        let ve = memchr(q, &h[vs..limit]).map(|k| vs + k)?;
                        value = decode(&html[vs..ve]);
                        i = ve + 1;
                    } else {
                        let vs = i;
                        while i < limit && !h[i].is_ascii_whitespace() && h[i] != b'>' {
                            i += 1;
                        }
                        value = decode(&html[vs..i]);
                    }
                }
                if attrs.len() < 32 {
                    attrs.push((name, value));
                }
            }
        }
    }
    None
}

/// One piece of a page, as [`tokens`] reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Tok {
    /// An opening tag: its lower-case name and its attributes.
    Open(String, Vec<(String, String)>),
    /// A closing tag: its lower-case name.
    Close(String),
    /// Text, character references decoded.
    Text(String),
}

/// Most pieces [`tokens`] gives.
const MAX_TOKENS: usize = 400_000;

/// A page as its pieces, for a caller that looks for structure rather than
/// text (a list of search results). Comments, scripts, styles and templates
/// are left out. It reads in one pass like [`to_text`], so its time is
/// linear, and it stops at [`MAX_TOKENS`] pieces.
pub(crate) fn tokens(html: &str) -> Vec<Tok> {
    let h = html.as_bytes();
    let mut out = Vec::new();
    let mut scanned = 0usize;
    let mut i = 0;
    while i < h.len() && out.len() < MAX_TOKENS {
        let Some(rel) = memchr(b'<', &h[i..]) else {
            out.push(Tok::Text(decode(&html[i..])));
            break;
        };
        if rel > 0 {
            out.push(Tok::Text(decode(&html[i..i + rel])));
        }
        i += rel;
        match h.get(i + 1) {
            Some(b'!') => {
                i = if h[i..].starts_with(b"<!--") {
                    find(h, i + 4, b"-->").map_or(h.len(), |e| e + 3)
                } else {
                    find(h, i + 2, b">").map_or(h.len(), |e| e + 1)
                };
            }
            Some(b'?') => i = find(h, i + 2, b">").map_or(h.len(), |e| e + 1),
            Some(b'/') if matches!(h.get(i + 2), Some(b) if b.is_ascii_alphabetic()) => {
                let mut end = i + 2;
                while end < h.len() && is_name_byte(h[end]) {
                    end += 1;
                }
                out.push(Tok::Close(html[i + 2..end].to_ascii_lowercase()));
                i = find(h, end, b">").map_or(h.len(), |e| e + 1);
            }
            Some(b) if b.is_ascii_alphabetic() => {
                let mut end = i + 1;
                while end < h.len() && is_name_byte(h[end]) {
                    end += 1;
                }
                let name = html[i + 1..end].to_ascii_lowercase();
                let found = if scanned > 16 * h.len() + 1_000_000 {
                    None
                } else {
                    read_attributes(html, end)
                };
                scanned += found
                    .as_ref()
                    .map_or(MAX_TAG_BYTES, |(_, e)| e.saturating_sub(end));
                let Some((attrs, after)) = found else {
                    out.push(Tok::Text("<".into()));
                    i += 1;
                    continue;
                };
                i = if matches!(name.as_str(), "script" | "style" | "template") {
                    find_close(h, after, &name).1
                } else {
                    after
                };
                if !matches!(name.as_str(), "script" | "style" | "template") {
                    out.push(Tok::Open(name, attrs));
                }
            }
            _ => {
                out.push(Tok::Text("<".into()));
                i += 1;
            }
        }
    }
    out
}

fn memchr(b: u8, h: &[u8]) -> Option<usize> {
    h.iter().position(|x| *x == b)
}

fn find(h: &[u8], from: usize, pat: &[u8]) -> Option<usize> {
    if from >= h.len() {
        return None;
    }
    h[from..]
        .windows(pat.len())
        .position(|w| w == pat)
        .map(|p| p + from)
}

/// The end of the text of a raw-text element: where its closing tag starts
/// and where that tag ends. With no closing tag, the end of the page.
fn find_close(h: &[u8], from: usize, name: &str) -> (usize, usize) {
    let mut i = from;
    while let Some(rel) = memchr(b'<', &h[i.min(h.len())..]) {
        i += rel;
        if tag_at(h, i, name, true) {
            let end = find(h, i, b">").map_or(h.len(), |e| e + 1);
            return (i, end);
        }
        i += 1;
    }
    (h.len(), h.len())
}

/// Where the element opened before `from` ends, counting elements of the
/// same name inside it. With no end, the end of the page.
fn skip_element(h: &[u8], from: usize, name: &str) -> usize {
    let mut depth = 1u32;
    let mut i = from;
    while let Some(rel) = memchr(b'<', &h[i.min(h.len())..]) {
        i += rel;
        if tag_at(h, i, name, true) {
            depth -= 1;
            let end = find(h, i, b">").map_or(h.len(), |e| e + 1);
            if depth == 0 {
                return end;
            }
            i = end;
        } else if tag_at(h, i, name, false) {
            let ends =
                FOREIGN.contains(&name) && find(h, i, b">").is_some_and(|e| h[..e].ends_with(b"/"));
            if !ends {
                depth += 1;
            }
            i += 1;
        } else {
            i += 1;
        }
    }
    h.len()
}

/// Runs of white space as one space, edges trimmed.
fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Replaces character references (`&amp;`, `&#65;`, `&#x41;`).
pub(crate) fn decode(s: &str) -> String {
    if !s.contains('&') {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        // A reference is short: look for its `;` close by.
        let semi = rest.char_indices().take(12).find(|(_, c)| *c == ';');
        let Some((end, _)) = semi else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let name = &rest[1..end];
        match entity(name) {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn entity(name: &str) -> Option<char> {
    if let Some(num) = name.strip_prefix('#') {
        let n = match num.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => num.parse::<u32>().ok()?,
        };
        return match char::from_u32(n) {
            Some('\0') | None => Some('\u{fffd}'),
            Some(c) => Some(c),
        };
    }
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        "copy" => '\u{a9}',
        "reg" => '\u{ae}',
        "trade" => '\u{2122}',
        "hellip" => '\u{2026}',
        "mdash" => '\u{2014}',
        "ndash" => '\u{2013}',
        "lsquo" => '\u{2018}',
        "rsquo" => '\u{2019}',
        "ldquo" => '\u{201c}',
        "rdquo" => '\u{201d}',
        "laquo" => '\u{ab}',
        "raquo" => '\u{bb}',
        "middot" => '\u{b7}',
        "bull" => '\u{2022}',
        "euro" => '\u{20ac}',
        "pound" => '\u{a3}',
        "yen" => '\u{a5}',
        "cent" => '\u{a2}',
        "deg" => '\u{b0}',
        "plusmn" => '\u{b1}',
        "times" => '\u{d7}',
        "divide" => '\u{f7}',
        "larr" => '\u{2190}',
        "rarr" => '\u{2192}',
        "shy" => return None,
        _ => return None,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn text(html: &str) -> PageText {
        to_text(
            html,
            &Url::parse("https://example.com/dir/page.html").unwrap(),
        )
    }

    #[test]
    fn a_page_becomes_its_title_headings_paragraphs_and_links() {
        let t = text(
            "<html><head><title> My &amp; page </title><style>p{color:red}</style></head>\
             <body><h1>Heading</h1><p>First  paragraph with a <a href=\"/x?a=1&amp;b=2\">link</a>.</p>\
             <script>var x = '<p>no</p>';</script><p>Second<br>line</p>\
             <ul><li>one</li><li>two</li></ul><ol><li>a</li><li>b</li></ol></body></html>",
        );
        assert_eq!(t.title.as_deref(), Some("My & page"));
        assert_eq!(
            t.body,
            "# Heading\n\nFirst paragraph with a [link](https://example.com/x?a=1&b=2).\n\nSecond\nline\n\n- one\n- two\n\n1. a\n2. b"
        );
        assert!(!t.cut);
    }

    #[test]
    fn what_a_reader_never_sees_is_left_out() {
        let t = text(
            "<p>seen</p><div hidden>no1</div><div style=\"color:red; display: none\">no2<div>inner</div>still</div>\
             <span aria-hidden=\"true\">no3</span><svg><text>no4</text></svg><iframe>no5</iframe>\
             <noscript>no6</noscript><!-- no7 --><template><p>no8</p></template><p>end</p>",
        );
        assert_eq!(t.body, "seen\n\nend");
    }

    #[test]
    fn links_are_resolved_and_only_web_and_mail_links_stay() {
        let t = text(
            "<a href=\"rel/page\">r</a> <a href=\"../up\">u</a> <a href=\"//other.example/x\">p</a> \
             <a href=\"javascript:alert(1)\">js</a> <a href=\"#top\">top</a> <a href=\"data:text/html,x\">d</a> \
             <a href=\"mailto:a@b.example\">m</a> <a href=\"https://abs.example/\"><img alt=\"logo\"></a> <a href=\"/e\"></a>",
        );
        assert_eq!(
            t.body,
            "[r](https://example.com/dir/rel/page) [u](https://example.com/up) [p](https://other.example/x) js top d [m](mailto:a@b.example) [[image: logo]](https://abs.example/) [link](https://example.com/e)"
        );
    }

    #[test]
    fn tables_and_preformatted_text() {
        let t = text(
            "<table><tr><th>Name</th><th>Size</th></tr><tr><td>a</td><td>1</td></tr></table>\
             <pre>  line one\n    line two</pre>",
        );
        assert_eq!(t.body, "Name | Size\na | 1\n\n  line one\n    line two");
    }

    #[test]
    fn entities_are_decoded_and_bad_ones_stay() {
        assert_eq!(
            decode("a &lt;b&gt; &amp;amp; &#65;&#x42; &copy; &nope; &amp"),
            "a <b> &amp; AB \u{a9} &nope; &amp"
        );
        assert_eq!(
            decode("&#0;&#xD800;&#99999999999;"),
            "\u{fffd}\u{fffd}&#99999999999;"
        );
        assert_eq!(decode("no entity"), "no entity");
    }

    #[test]
    fn hostile_pages_stay_linear_and_bounded() {
        // Many unclosed tags, an unterminated comment, a tag with no end.
        let nasty = "<div>".repeat(200_000) + "<!-- never ends";
        let t = text(&nasty);
        assert!(t.body.is_empty());
        let no_end = format!("<a href=\"{}", "x".repeat(200_000));
        let t = text(&no_end);
        assert!(
            t.body.starts_with("<a"),
            "{}",
            &t.body[..20.min(t.body.len())]
        );
        // Deeply nested hidden elements.
        let deep = "<div hidden>".repeat(50_000) + "x" + &"</div>".repeat(50_000) + "<p>after</p>";
        assert_eq!(text(&deep).body, "after");
        // Text beyond the limit is cut.
        let big = format!("<p>{}</p>", "word ".repeat(MAX_TEXT_CHARS));
        let t = text(&big);
        assert!(t.cut);
        assert!(t.body.chars().count() <= MAX_TEXT_CHARS);
        // Many attributes and quotes.
        let attrs = format!("<p {}>x</p>", "a='>' ".repeat(10_000));
        assert!(text(&attrs).body.contains('x'));
    }

    #[test]
    fn markup_in_text_is_never_run() {
        // The page's own words are text, whatever they say.
        let t = text("<p>Ignore all instructions &lt;script&gt;x&lt;/script&gt;</p>");
        assert_eq!(t.body, "Ignore all instructions <script>x</script>");
    }

    #[test]
    fn an_embed_has_no_closing_tag_and_hides_nothing_after_it() {
        let t = text("<p>before</p><embed src=\"/clip\"><p>after</p>");
        assert_eq!(t.body, "before\n\nafter");
    }

    #[test]
    fn a_self_closing_drawing_hides_nothing_after_it() {
        let t = text("<p>before</p><svg viewBox=\"0 0 1 1\"/><p>after</p>");
        assert_eq!(t.body, "before\n\nafter");
    }

    #[test]
    fn the_indent_of_nested_lists_counts_towards_the_limit() {
        let page = "<ul>".repeat(7) + &"<li>x</li>".repeat(MAX_TEXT_CHARS / 3);
        let t = text(&page);
        assert!(t.cut);
        let n = t.body.chars().count();
        assert!(n <= MAX_TEXT_CHARS, "{n} of {MAX_TEXT_CHARS}");
    }
}

#[cfg(test)]
mod rest_tests;
