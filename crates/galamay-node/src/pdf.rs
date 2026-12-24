//! The text of a PDF, read with fixed limits on everything an attacker's file
//! could make large: file size, objects, pages, the size of each stream after
//! it is unpacked, all unpacked data together, the text, and the time.
//!
//! Nothing inside the file is run or followed: no script, no link, no
//! embedded file, no form action, no font program. Only the page tree, the
//! content streams and the fonts' character maps are read. The file is
//! indexed by looking for its `N G obj` markers, not by trusting its
//! cross-reference tables, so a damaged file is still read as far as it goes.
//! An encrypted file is not read.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Largest PDF Galamay reads, in bytes.
pub(crate) const PDF_MAX_BYTES: u64 = 32 * 1024 * 1024;
/// Most objects indexed.
const MAX_OBJECTS: usize = 400_000;
/// The most objects read from one object stream.
const IN_STREAM_MAX: usize = 100_000;
/// Most nodes of the page tree visited.
const MAX_PAGE_NODES: usize = 300_000;
/// Most pages counted; more are said to be "at least" this many.
pub(crate) const MAX_PAGES: usize = 100_000;
/// Largest one stream may be after it is unpacked.
const STREAM_MAX: usize = 16 * 1024 * 1024;
/// Most unpacked data of one reading, all streams together.
const UNPACKED_MAX: usize = 128 * 1024 * 1024;
/// Most text taken from one page.
const PAGE_TEXT_MAX: usize = 1024 * 1024;
/// Most text taken from one PDF.
pub(crate) const TEXT_MAX: usize = 4 * 1024 * 1024;
/// Longest one reading may take.
const TIME_MAX: Duration = Duration::from_secs(8);
/// Deepest nesting of arrays and dictionaries read.
const DEPTH_MAX: usize = 24;
/// Most values read from one object or stream.
const VALUES_MAX: usize = 200_000;
/// Most codes of one character map.
const MAP_MAX: usize = 100_000;
/// Most bytes of a character map read as the characters of one code (the
/// PDF standard's own limit).
const CODE_TEXT_MAX: usize = 512;
/// Most memory the character maps of all fonts together may take, and what
/// one code is counted as besides its characters.
const MAPS_MAX: usize = 64 * 1024 * 1024;
const CODE_COST: usize = 64;
/// The last code of a range, counted from its first.
const RANGE_MAX: u32 = 65_535;
/// Most form XObjects entered from one page, and how deep.
const FORMS_MAX: usize = 50;
/// The most streams the content of one page is put together from.
const PARTS_MAX: usize = 256;
const FORM_DEPTH: usize = 2;

/// Why a PDF gives no text.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum PdfError {
    /// It is encrypted.
    Encrypted,
    /// It has no page Galamay can find.
    NoPages,
    /// The time ran out before a page was found.
    TooLong,
}

/// Why a reading stopped before the end.
const STOPPED_LATE: &str = "reading took too long and was stopped";
const STOPPED_FULL: &str = "the PDF holds more packed data than Galamay unpacks";

/// What was read of a PDF.
#[derive(Debug)]
pub(crate) struct PdfText {
    /// Pages found.
    pub pages: usize,
    /// More pages than [`MAX_PAGES`] exist; `pages` is a lower bound.
    pub pages_capped: bool,
    /// The text read so far, each page after a `--- page N ---` line.
    pub text: String,
    /// Every page was looked at (the reading was not stopped early).
    pub done: bool,
    /// A part of what was read is over a limit, damaged or packed in a way
    /// Galamay does not know, so text may be missing.
    pub partial: bool,
    /// Why the reading stopped before the end, in plain words.
    pub stopped: Option<&'static str>,
    /// Some page has text.
    pub any_text: bool,
    /// Text in fonts without a character map, which could not be read.
    pub unreadable: bool,
}

// ---------------------------------------------------------------------------
// Objects

#[derive(Debug, Clone)]
enum Obj {
    Null,
    Num(f64),
    Name(String),
    Str(Vec<u8>),
    Arr(Vec<Obj>),
    Dict(Dict),
    Ref(u32),
    /// A keyword: an operator of a content stream, or a closing mark.
    Op(String),
}

type Dict = Vec<(String, Obj)>;

fn dget<'a>(d: &'a Dict, key: &str) -> Option<&'a Obj> {
    d.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn is_ws(b: u8) -> bool {
    matches!(b, 0 | 9 | 10 | 12 | 13 | 32)
}

fn is_delim(b: u8) -> bool {
    matches!(
        b,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

fn is_regular(b: u8) -> bool {
    !is_ws(b) && !is_delim(b)
}

struct Lex<'a> {
    d: &'a [u8],
    p: usize,
    /// Values left to read.
    budget: usize,
    /// Whether `N G R` is read as a reference.
    refs: bool,
    /// A limit ended the reading, not the data.
    short: bool,
}

impl<'a> Lex<'a> {
    fn new(d: &'a [u8], p: usize, refs: bool) -> Self {
        Lex {
            d,
            p,
            budget: VALUES_MAX,
            refs,
            short: false,
        }
    }

    fn skip_ws(&mut self) {
        while let Some(&b) = self.d.get(self.p) {
            if is_ws(b) {
                self.p += 1;
            } else if b == b'%' {
                while self.d.get(self.p).is_some_and(|c| !matches!(c, 10 | 13)) {
                    self.p += 1;
                }
            } else {
                break;
            }
        }
    }

    fn peek_word(&mut self, word: &[u8]) -> bool {
        self.skip_ws();
        self.d.get(self.p..self.p + word.len()) == Some(word)
            && self
                .d
                .get(self.p + word.len())
                .is_none_or(|&b| !is_regular(b))
    }

    /// The next value, or `None` at the end of the data or when limits run out.
    fn value(&mut self, depth: usize) -> Option<Obj> {
        self.skip_ws();
        if depth > DEPTH_MAX || self.budget == 0 {
            self.short |= self.p < self.d.len();
            return None;
        }
        self.budget -= 1;
        let b = *self.d.get(self.p)?;
        match b {
            b'/' => {
                self.p += 1;
                Some(Obj::Name(self.name()))
            }
            b'(' => {
                self.p += 1;
                Some(Obj::Str(self.literal()))
            }
            b'<' if self.d.get(self.p + 1) == Some(&b'<') => {
                self.p += 2;
                let mut dict = Dict::new();
                loop {
                    self.skip_ws();
                    if self.d.get(self.p..self.p + 2) == Some(b">>") {
                        self.p += 2;
                        break;
                    }
                    let key = match self.value(depth + 1)? {
                        Obj::Name(n) => n,
                        Obj::Op(s) if s == ">>" => break,
                        _ => continue,
                    };
                    self.skip_ws();
                    if self.d.get(self.p..self.p + 2) == Some(b">>") {
                        self.p += 2;
                        break;
                    }
                    let v = self.value(depth + 1)?;
                    dict.push((key, v));
                }
                Some(Obj::Dict(dict))
            }
            b'<' => {
                self.p += 1;
                Some(Obj::Str(self.hex()))
            }
            b'[' => {
                self.p += 1;
                let mut items = Vec::new();
                loop {
                    match self.value(depth + 1)? {
                        Obj::Op(s) if s == "]" => break,
                        v => items.push(v),
                    }
                }
                Some(Obj::Arr(items))
            }
            b']' | b')' | b'{' | b'}' => {
                self.p += 1;
                Some(Obj::Op((b as char).to_string()))
            }
            b'>' => {
                self.p += if self.d.get(self.p + 1) == Some(&b'>') {
                    2
                } else {
                    1
                };
                Some(Obj::Op(">>".into()))
            }
            b'0'..=b'9' | b'+' | b'-' | b'.' => Some(self.number()),
            _ => {
                let start = self.p;
                // A byte that starts no word is a case of its own above, or
                // was skipped as space, so this one belongs to the word.
                self.p += 1;
                while self.d.get(self.p).is_some_and(|&c| is_regular(c)) {
                    self.p += 1;
                }
                let word = std::str::from_utf8(&self.d[start..self.p]).unwrap_or("");
                Some(match word {
                    "true" | "false" | "null" => Obj::Null,
                    w => Obj::Op(w.chars().take(32).collect()),
                })
            }
        }
    }

    fn name(&mut self) -> String {
        let mut out = Vec::new();
        while let Some(&c) = self.d.get(self.p) {
            if !is_regular(c) {
                break;
            }
            self.p += 1;
            if c == b'#' {
                let hex = self.d.get(self.p..self.p + 2).and_then(|h| {
                    std::str::from_utf8(h)
                        .ok()
                        .and_then(|s| u8::from_str_radix(s, 16).ok())
                });
                if let Some(v) = hex {
                    out.push(v);
                    self.p += 2;
                    continue;
                }
            }
            out.push(c);
            if out.len() >= 128 {
                break;
            }
        }
        String::from_utf8_lossy(&out).into_owned()
    }

    fn literal(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut level = 1usize;
        while let Some(&c) = self.d.get(self.p) {
            self.p += 1;
            match c {
                b'(' => {
                    level += 1;
                    out.push(c);
                }
                b')' => {
                    level -= 1;
                    if level == 0 {
                        break;
                    }
                    out.push(c);
                }
                b'\\' => {
                    let Some(&e) = self.d.get(self.p) else { break };
                    self.p += 1;
                    match e {
                        b'n' => out.push(10),
                        b'r' => out.push(13),
                        b't' => out.push(9),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'0'..=b'7' => {
                            let mut v = u32::from(e - b'0');
                            for _ in 0..2 {
                                match self.d.get(self.p) {
                                    Some(&o @ b'0'..=b'7') => {
                                        v = v * 8 + u32::from(o - b'0');
                                        self.p += 1;
                                    }
                                    _ => break,
                                }
                            }
                            out.push((v & 0xFF) as u8);
                        }
                        10 => {}
                        13 => {
                            if self.d.get(self.p) == Some(&10) {
                                self.p += 1;
                            }
                        }
                        other => out.push(other),
                    }
                }
                _ => out.push(c),
            }
            if out.len() > STREAM_MAX {
                break;
            }
        }
        out
    }

    fn hex(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut high: Option<u8> = None;
        while let Some(&c) = self.d.get(self.p) {
            self.p += 1;
            if c == b'>' {
                break;
            }
            let v = match c {
                b'0'..=b'9' => c - b'0',
                b'a'..=b'f' => c - b'a' + 10,
                b'A'..=b'F' => c - b'A' + 10,
                _ => continue,
            };
            match high.take() {
                Some(h) => out.push(h << 4 | v),
                None => high = Some(v),
            }
            if out.len() > STREAM_MAX {
                break;
            }
        }
        if let Some(h) = high {
            out.push(h << 4);
        }
        out
    }

    fn number(&mut self) -> Obj {
        let start = self.p;
        let mut real = false;
        self.p += 1;
        while let Some(&c) = self.d.get(self.p) {
            match c {
                b'0'..=b'9' => {}
                b'.' => real = true,
                _ => break,
            }
            self.p += 1;
        }
        // A number run into letters (`1.5Tf`) ends where the letters start.
        let text = std::str::from_utf8(&self.d[start..self.p]).unwrap_or("0");
        let v: f64 = text.parse().unwrap_or(0.0);
        if self.refs && !real && v >= 0.0 && v < f64::from(u32::MAX) {
            // `N G R`?
            let save = self.p;
            self.skip_ws();
            let g0 = self.p;
            while self.d.get(self.p).is_some_and(u8::is_ascii_digit) {
                self.p += 1;
            }
            if self.p > g0 && self.p - g0 <= 5 {
                self.skip_ws();
                if self.d.get(self.p) == Some(&b'R')
                    && self.d.get(self.p + 1).is_none_or(|&b| !is_regular(b))
                {
                    self.p += 1;
                    return Obj::Ref(v as u32);
                }
            }
            self.p = save;
        }
        Obj::Num(v)
    }
}

// ---------------------------------------------------------------------------
// Streams

/// The object number of `N G obj` when `obj` starts at `j`.
fn header_before(d: &[u8], j: usize) -> Option<u32> {
    let mut k = j;
    let before = k;
    while k > 0 && is_ws(d[k - 1]) {
        k -= 1;
    }
    if k == before {
        return None;
    }
    let gen_end = k;
    while k > 0 && d[k - 1].is_ascii_digit() {
        k -= 1;
    }
    if k == gen_end {
        return None;
    }
    let before = k;
    while k > 0 && is_ws(d[k - 1]) {
        k -= 1;
    }
    if k == before {
        return None;
    }
    let num_end = k;
    while k > 0 && d[k - 1].is_ascii_digit() {
        k -= 1;
    }
    if k == num_end || num_end - k > 9 || (k > 0 && is_regular(d[k - 1])) {
        return None;
    }
    std::str::from_utf8(&d[k..num_end])
        .ok()
        .and_then(|digits| digits.parse().ok())
}

fn find(d: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    if from >= d.len() {
        return None;
    }
    d[from..]
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|i| i + from)
}

fn inflate(input: &[u8], max: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut z = flate2::read::ZlibDecoder::new(input).take(max as u64 + 1);
    let failed = z.read_to_end(&mut out).is_err();
    if failed && out.is_empty() && input.len() > 2 {
        // Some files have a wrong header or checksum: the data itself may be fine.
        out.clear();
        let mut raw = flate2::read::DeflateDecoder::new(&input[2..]).take(max as u64 + 1);
        let _ = raw.read_to_end(&mut out);
    }
    (out.len() <= max).then_some(out)
}

fn ascii_hex(input: &[u8]) -> Vec<u8> {
    let mut lx = Lex::new(input, 0, false);
    lx.hex()
}

fn ascii85(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut group = [0u8; 5];
    let mut n = 0;
    let mut i = 0;
    if input.starts_with(b"<~") {
        i = 2;
    }
    while let Some(&c) = input.get(i) {
        i += 1;
        match c {
            b'~' => break,
            b'z' if n == 0 => out.extend_from_slice(&[0; 4]),
            b'!'..=b'u' => {
                group[n] = c - b'!';
                n += 1;
                if n == 5 {
                    let v = group
                        .iter()
                        .fold(0u32, |a, &g| a.wrapping_mul(85).wrapping_add(u32::from(g)));
                    out.extend_from_slice(&v.to_be_bytes());
                    n = 0;
                }
            }
            _ => {}
        }
        if out.len() > STREAM_MAX {
            break;
        }
    }
    if n > 1 {
        for g in group.iter_mut().skip(n) {
            *g = 84;
        }
        let v = group
            .iter()
            .fold(0u32, |a, &g| a.wrapping_mul(85).wrapping_add(u32::from(g)));
        out.extend_from_slice(&v.to_be_bytes()[..n - 1]);
    }
    out
}

fn run_length(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(&l) = input.get(i) {
        i += 1;
        match l {
            0..=127 => {
                let n = usize::from(l) + 1;
                out.extend_from_slice(input.get(i..i + n).unwrap_or(&input[i.min(input.len())..]));
                i += n;
            }
            129..=255 => {
                if let Some(&b) = input.get(i) {
                    out.extend(std::iter::repeat_n(b, 257 - usize::from(l)));
                }
                i += 1;
            }
            128 => break,
        }
        if out.len() > STREAM_MAX {
            break;
        }
    }
    out
}

// ---------------------------------------------------------------------------
// The document

#[derive(Clone, Copy)]
enum Loc {
    File(usize),
    InStream { stream: u32, at: usize },
}

#[derive(Clone, Copy)]
struct Entry {
    loc: Loc,
    /// Where in the file it stands: the later definition wins.
    pos: usize,
    stream: Option<(usize, usize)>,
}

struct Doc<'a> {
    d: &'a [u8],
    /// The file that is read, by which a test names it to say that the time
    /// ran out.
    from: &'a Path,
    objs: HashMap<u32, Entry>,
    unpacked: usize,
    /// Something was left out because no more may be unpacked.
    full: bool,
    deadline: Instant,
    /// Something was left out because the time ran out.
    cut: bool,
    /// Something else was left out (see [`PdfText::partial`]).
    partial: bool,
    /// What the character maps may still take.
    maps: Room,
    stm_cache: HashMap<u32, Rc<Vec<u8>>>,
    fonts: HashMap<u32, Rc<Font>>,
    /// The forms seen, and whether each may show text.
    forms: HashMap<u32, bool>,
}

/// What the trailers of a file say. Only this is kept: many trailers may name
/// the same large data.
#[derive(Default)]
struct Trailer {
    /// The catalog, as the last trailer that names one has it.
    root: Option<Obj>,
    encrypted: bool,
}

impl Trailer {
    fn take(&mut self, d: Dict) {
        for (key, value) in d {
            match key.as_str() {
                "Root" => self.root = Some(value),
                "Encrypt" => self.encrypted = true,
                _ => {}
            }
        }
    }
}

impl<'a> Doc<'a> {
    /// Whether the time ran out. Who asks leaves something out when it did.
    fn late(&mut self) -> bool {
        self.cut |=
            Instant::now() >= self.deadline || crate::fault::at("pdf.late", self.from).is_err();
        self.cut
    }

    /// Finds every `N G obj` and the data of the streams that follow.
    fn index(d: &'a [u8], from: &'a Path, deadline: Instant) -> (Doc<'a>, Vec<u32>, Trailer) {
        let mut doc = Doc {
            d,
            from,
            objs: HashMap::new(),
            unpacked: 0,
            full: false,
            deadline,
            cut: false,
            partial: false,
            maps: Room::of(MAPS_MAX),
            stm_cache: HashMap::new(),
            fonts: HashMap::new(),
            forms: HashMap::new(),
        };
        let mut object_streams = Vec::new();
        let mut trailer = Trailer::default();
        let mut i = 0usize;
        let mut count = 0usize;
        while let Some(j) = find(d, i, b"obj") {
            i = j + 3;
            if doc.late() {
                break;
            }
            if count >= MAX_OBJECTS {
                doc.partial = true;
                break;
            }
            let Some(num) = header_before(d, j) else {
                continue;
            };
            let mut lx = Lex::new(d, j + 3, true);
            let Some(value) = lx.value(0) else {
                doc.partial |= lx.short;
                continue;
            };
            let mut stream = None;
            if let Obj::Dict(dd) = &value
                && lx.peek_word(b"stream")
            {
                let mut s = lx.p + 6;
                if d.get(s) == Some(&13) && d.get(s + 1) == Some(&10) {
                    s += 2;
                } else if matches!(d.get(s), Some(10 | 13)) {
                    s += 1;
                }
                let declared = match dget(dd, "Length") {
                    Some(Obj::Num(n)) if *n >= 0.0 && *n < d.len() as f64 => Some(*n as usize),
                    _ => None,
                };
                let end = declared
                    .filter(|&l| {
                        let mut e = s + l;
                        while d.get(e).is_some_and(|&b| is_ws(b)) {
                            e += 1;
                        }
                        d.get(e..e + 9) == Some(b"endstream")
                    })
                    .map(|l| s + l)
                    .or_else(|| find(d, s, b"endstream"))
                    .unwrap_or(d.len());
                stream = Some((s.min(d.len()), end.max(s).min(d.len())));
                i = end.max(i);
            }
            if let Obj::Dict(dd) = &value {
                match dget(dd, "Type") {
                    Some(Obj::Name(t)) if t == "ObjStm" && stream.is_some() => {
                        object_streams.push(num);
                    }
                    Some(Obj::Name(t)) if t == "XRef" => trailer.take(dd.clone()),
                    _ => {}
                }
            }
            count += 1;
            // The file is gone through from its start: what is written
            // later replaces what has its number.
            doc.objs.insert(
                num,
                Entry {
                    loc: Loc::File(j + 3),
                    pos: j,
                    stream,
                },
            );
        }
        // Trailer dictionaries.
        let mut t = 0usize;
        while let Some(j) = find(d, t, b"trailer") {
            t = j + 7;
            if doc.late() {
                break;
            }
            let mut lx = Lex::new(d, t, true);
            if let Some(Obj::Dict(dd)) = lx.value(0) {
                trailer.take(dd);
            }
        }
        (doc, object_streams, trailer)
    }

    /// Makes the objects inside object streams known.
    fn open_object_streams(&mut self, streams: &[u32]) {
        for &s in streams {
            if self.late() {
                return;
            }
            let Some((Obj::Dict(dict), stream)) = self.load(s) else {
                continue;
            };
            // Where the stream stands, which it does: it was loaded.
            let pos = self.objs.get(&s).map_or(0, |e| e.pos);
            let n = match dget(&dict, "N") {
                Some(Obj::Num(n)) if *n >= 0.0 => *n as usize,
                _ => continue,
            };
            let first = match dget(&dict, "First") {
                Some(Obj::Num(n)) if *n >= 0.0 => *n as usize,
                _ => continue,
            };
            let Some(data) = self.decode(&dict, stream) else {
                continue;
            };
            let data = Rc::new(data);
            let mut lx = Lex::new(&data, 0, false);
            let mut pairs = Vec::new();
            self.partial |= n > IN_STREAM_MAX;
            for _ in 0..n.min(IN_STREAM_MAX) {
                let (Some(Obj::Num(a)), Some(Obj::Num(b))) = (lx.value(0), lx.value(0)) else {
                    break;
                };
                pairs.push((a as u32, b as usize));
            }
            for (num, off) in pairs {
                let keep = match self.objs.get(&num) {
                    Some(x) => x.pos < pos,
                    None => {
                        self.partial |= self.objs.len() >= MAX_OBJECTS;
                        self.objs.len() < MAX_OBJECTS
                    }
                };
                if keep {
                    self.objs.insert(
                        num,
                        Entry {
                            loc: Loc::InStream {
                                stream: s,
                                at: first.saturating_add(off),
                            },
                            pos,
                            stream: None,
                        },
                    );
                }
            }
            self.stm_cache.insert(s, data);
        }
    }

    fn load(&mut self, num: u32) -> Option<(Obj, Option<(usize, usize)>)> {
        // One object may be long and be named very often.
        if self.late() {
            return None;
        }
        let e = self.objs.get(&num).copied()?;
        match e.loc {
            Loc::File(off) => {
                let mut lx = Lex::new(self.d, off, true);
                let value = lx.value(0);
                self.partial |= lx.short;
                value.map(|value| (value, e.stream))
            }
            Loc::InStream { stream, at } => {
                // An object is known to be in a stream once that is unpacked.
                let data = self.stm_cache.get(&stream).cloned().unwrap_or_default();
                let mut lx = Lex::new(&data, at, true);
                let value = lx.value(0);
                self.partial |= lx.short;
                value.map(|value| (value, None))
            }
        }
    }

    /// Follows references (a few steps) to the value they name.
    fn resolve(&mut self, o: &Obj) -> Obj {
        let mut cur = o.clone();
        for _ in 0..8 {
            match cur {
                Obj::Ref(n) => match self.load(n) {
                    Some((v, _)) => cur = v,
                    None => return Obj::Null,
                },
                other => return other,
            }
        }
        Obj::Null
    }

    fn dict_of(&mut self, o: &Obj) -> Option<Dict> {
        match self.resolve(o) {
            Obj::Dict(d) => Some(d),
            _ => None,
        }
    }

    /// The unpacked data of a stream whose dictionary is `dict`.
    fn decode(&mut self, dict: &Dict, span: Option<(usize, usize)>) -> Option<Vec<u8>> {
        let (s, e) = span?;
        if self.late() {
            return None;
        }
        let data = self.unpack(dict, s, e);
        self.partial |= data.as_ref().is_none_or(|d| d.len() > STREAM_MAX);
        data
    }

    fn unpack(&mut self, dict: &Dict, s: usize, e: usize) -> Option<Vec<u8>> {
        // The range of a stream lies in the file.
        let mut data = self.d.get(s..e).unwrap_or_default().to_vec();
        let filters: Vec<String> = match dget(dict, "Filter").map(|f| self.resolve(f)) {
            None | Some(Obj::Null) => Vec::new(),
            Some(Obj::Name(n)) => vec![n],
            Some(Obj::Arr(a)) if a.len() > 4 => return None,
            Some(Obj::Arr(a)) => a
                .iter()
                .filter_map(|x| match self.resolve(x) {
                    Obj::Name(n) => Some(n),
                    _ => None,
                })
                .collect(),
            _ => return None,
        };
        if let Some(p) = dget(dict, "DecodeParms").or_else(|| dget(dict, "DP")) {
            let parms = match self.resolve(p) {
                Obj::Arr(a) => a.first().cloned().unwrap_or(Obj::Null),
                other => other,
            };
            if let Some(pd) = self.dict_of(&parms) {
                if matches!(dget(&pd, "Predictor"), Some(Obj::Num(n)) if *n > 1.0) {
                    // A predictor is not undone: such a stream is not read.
                    return None;
                }
            }
        }
        for f in &filters {
            data = match f.as_str() {
                "FlateDecode" | "Fl" => {
                    if self.unpacked >= UNPACKED_MAX {
                        self.full = true;
                        return None;
                    }
                    let left = UNPACKED_MAX - self.unpacked;
                    let out = inflate(&data, STREAM_MAX.min(left));
                    // Too large only because of what was unpacked before.
                    self.full |= out.is_none() && left < STREAM_MAX;
                    out?
                }
                "ASCIIHexDecode" | "AHx" => ascii_hex(&data),
                "ASCII85Decode" | "A85" => ascii85(&data),
                "RunLengthDecode" | "RL" => run_length(&data),
                _ => return None,
            };
        }
        self.unpacked += data.len();
        if self.unpacked > UNPACKED_MAX {
            self.full = true;
            return None;
        }
        Some(data)
    }

    /// The unpacked data of stream object `o` (a reference or the object).
    fn stream_of(&mut self, o: &Obj) -> Option<Vec<u8>> {
        let Obj::Ref(n) = o else { return None };
        let (v, span) = self.load(*n)?;
        let Obj::Dict(dict) = v else { return None };
        self.decode(&dict, span)
    }

    fn catalog_pages(&mut self, trailer: &Trailer) -> Option<u32> {
        let cat = self.dict_of(trailer.root.as_ref()?)?;
        match dget(&cat, "Pages") {
            Some(Obj::Ref(n)) => Some(*n),
            _ => None,
        }
    }

    /// Every page, in order, each with the node of the page tree it inherits
    /// its resources from, and whether there are more. Only numbers are
    /// kept: very many pages may name the same large resources.
    fn page_list(&mut self, trailer: &Trailer) -> (Vec<(u32, Option<u32>)>, bool) {
        let mut pages: Vec<(u32, Option<u32>)> = Vec::new();
        let mut capped = false;
        if let Some(root) = self.catalog_pages(trailer) {
            let mut seen: HashSet<u32> = HashSet::new();
            let mut stack: Vec<(u32, Option<u32>)> = vec![(root, None)];
            let mut nodes = 0usize;
            while let Some((n, inherited)) = stack.pop() {
                nodes += 1;
                if nodes > MAX_PAGE_NODES {
                    capped = true;
                    break;
                }
                if self.late() {
                    break;
                }
                if !seen.insert(n) {
                    continue;
                }
                let Some((Obj::Dict(d), _)) = self.load(n) else {
                    self.partial = true;
                    continue;
                };
                match dget(&d, "Kids").map(|k| self.resolve(k)) {
                    Some(Obj::Arr(kids)) => {
                        let from = match dget(&d, "Resources") {
                            Some(_) => Some(n),
                            None => inherited,
                        };
                        let mut below: Vec<(u32, Option<u32>)> = kids
                            .iter()
                            .filter_map(|k| match k {
                                Obj::Ref(k) => Some((*k, from)),
                                _ => None,
                            })
                            .collect();
                        if stack.len() + below.len() > MAX_PAGE_NODES {
                            // What comes after these is not visited any more.
                            capped = true;
                            stack.clear();
                        }
                        below.reverse();
                        stack.append(&mut below);
                    }
                    _ => {
                        if pages.len() >= MAX_PAGES {
                            capped = true;
                            break;
                        }
                        pages.push((n, inherited));
                    }
                }
            }
        }
        if pages.is_empty() {
            // No usable page tree: every object that says it is a page, by number.
            let mut nums: Vec<u32> = self.objs.keys().copied().collect();
            nums.sort_unstable();
            for n in nums {
                if pages.len() >= MAX_PAGES {
                    capped = true;
                    break;
                }
                if self.late() {
                    break;
                }
                if let Some((Obj::Dict(d), _)) = self.load(n) {
                    if matches!(dget(&d, "Type"), Some(Obj::Name(t)) if t == "Page") {
                        pages.push((n, None));
                    }
                }
            }
        }
        (pages, capped)
    }
}

// ---------------------------------------------------------------------------
// Fonts

#[derive(Default)]
struct Font {
    /// Codes are two bytes (a composite font).
    wide: bool,
    map: HashMap<u32, String>,
    table: Vec<Option<char>>,
    /// Text in this font cannot be turned into characters.
    opaque: bool,
}

impl Font {
    /// The characters of `s`, left there once they are `room` bytes: every
    /// code may stand for a long text.
    fn decode(&self, s: &[u8], room: usize, unreadable: &mut bool) -> String {
        let mut out = String::new();
        if self.wide {
            for pair in s.chunks(2) {
                if out.len() >= room {
                    break;
                }
                let code = pair.iter().fold(0u32, |a, &b| a << 8 | u32::from(b));
                match self.map.get(&code) {
                    Some(t) => out.push_str(t),
                    None if self.map.is_empty() => *unreadable = true,
                    None => {}
                }
            }
            return out;
        }
        for &b in s {
            if out.len() >= room {
                break;
            }
            if let Some(t) = self.map.get(&u32::from(b)) {
                out.push_str(t);
            } else if let Some(Some(c)) = self.table.get(usize::from(b)) {
                out.push(*c);
            } else if self.opaque && b >= 0x20 {
                *unreadable = true;
            }
        }
        out
    }
}

/// The characters of Windows code page 1252 for the bytes 0x80 to 0x9F.
const CP1252_HIGH: [char; 32] = [
    '\u{20AC}', ' ', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', ' ', '\u{017D}', ' ', ' ',
    '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}', '\u{02DC}',
    '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', ' ', '\u{017E}', '\u{0178}',
];

fn win_ansi() -> Vec<Option<char>> {
    (0..256u32)
        .map(|b| match b {
            0x20..=0x7E | 0xA0..=0xFF => char::from_u32(b),
            0x80..=0x9F => Some(CP1252_HIGH[(b - 0x80) as usize]),
            _ => None,
        })
        .collect()
}

/// A character for a glyph name of an encoding's `Differences`.
fn glyph(name: &str) -> Option<char> {
    const NAMES: &[(&str, char)] = &[
        ("space", ' '),
        ("exclam", '!'),
        ("quotedbl", '"'),
        ("numbersign", '#'),
        ("dollar", '$'),
        ("percent", '%'),
        ("ampersand", '&'),
        ("quotesingle", '\''),
        ("quoteright", '\u{2019}'),
        ("quoteleft", '\u{2018}'),
        ("parenleft", '('),
        ("parenright", ')'),
        ("asterisk", '*'),
        ("plus", '+'),
        ("comma", ','),
        ("hyphen", '-'),
        ("minus", '\u{2212}'),
        ("period", '.'),
        ("slash", '/'),
        ("colon", ':'),
        ("semicolon", ';'),
        ("less", '<'),
        ("equal", '='),
        ("greater", '>'),
        ("question", '?'),
        ("at", '@'),
        ("bracketleft", '['),
        ("backslash", '\\'),
        ("bracketright", ']'),
        ("asciicircum", '^'),
        ("underscore", '_'),
        ("grave", '`'),
        ("braceleft", '{'),
        ("bar", '|'),
        ("braceright", '}'),
        ("asciitilde", '~'),
        ("bullet", '\u{2022}'),
        ("endash", '\u{2013}'),
        ("emdash", '\u{2014}'),
        ("ellipsis", '\u{2026}'),
        ("quotedblleft", '\u{201C}'),
        ("quotedblright", '\u{201D}'),
        ("quotesinglbase", '\u{201A}'),
        ("quotedblbase", '\u{201E}'),
        ("fi", '\u{FB01}'),
        ("fl", '\u{FB02}'),
        ("ff", '\u{FB00}'),
        ("zero", '0'),
        ("one", '1'),
        ("two", '2'),
        ("three", '3'),
        ("four", '4'),
        ("five", '5'),
        ("six", '6'),
        ("seven", '7'),
        ("eight", '8'),
        ("nine", '9'),
        ("Euro", '\u{20AC}'),
        ("copyright", '\u{A9}'),
        ("registered", '\u{AE}'),
        ("trademark", '\u{2122}'),
        ("degree", '\u{B0}'),
        ("plusminus", '\u{B1}'),
        ("section", '\u{A7}'),
        ("paragraph", '\u{B6}'),
        ("multiply", '\u{D7}'),
        ("divide", '\u{F7}'),
        ("germandbls", '\u{DF}'),
        ("sterling", '\u{A3}'),
        ("yen", '\u{A5}'),
        ("cent", '\u{A2}'),
        ("currency", '\u{A4}'),
        ("guillemotleft", '\u{AB}'),
        ("guillemotright", '\u{BB}'),
        ("nbspace", '\u{A0}'),
        ("periodcentered", '\u{B7}'),
        ("dagger", '\u{2020}'),
        ("agrave", '\u{E0}'),
        ("aacute", '\u{E1}'),
        ("acircumflex", '\u{E2}'),
        ("atilde", '\u{E3}'),
        ("adieresis", '\u{E4}'),
        ("aring", '\u{E5}'),
        ("ae", '\u{E6}'),
        ("ccedilla", '\u{E7}'),
        ("egrave", '\u{E8}'),
        ("eacute", '\u{E9}'),
        ("ecircumflex", '\u{EA}'),
        ("edieresis", '\u{EB}'),
        ("igrave", '\u{EC}'),
        ("iacute", '\u{ED}'),
        ("icircumflex", '\u{EE}'),
        ("idieresis", '\u{EF}'),
        ("ntilde", '\u{F1}'),
        ("ograve", '\u{F2}'),
        ("oacute", '\u{F3}'),
        ("ocircumflex", '\u{F4}'),
        ("otilde", '\u{F5}'),
        ("odieresis", '\u{F6}'),
        ("oslash", '\u{F8}'),
        ("ugrave", '\u{F9}'),
        ("uacute", '\u{FA}'),
        ("ucircumflex", '\u{FB}'),
        ("udieresis", '\u{FC}'),
        ("yacute", '\u{FD}'),
        ("ydieresis", '\u{FF}'),
        ("Agrave", '\u{C0}'),
        ("Aacute", '\u{C1}'),
        ("Acircumflex", '\u{C2}'),
        ("Atilde", '\u{C3}'),
        ("Adieresis", '\u{C4}'),
        ("Aring", '\u{C5}'),
        ("AE", '\u{C6}'),
        ("Ccedilla", '\u{C7}'),
        ("Egrave", '\u{C8}'),
        ("Eacute", '\u{C9}'),
        ("Ecircumflex", '\u{CA}'),
        ("Edieresis", '\u{CB}'),
        ("Igrave", '\u{CC}'),
        ("Iacute", '\u{CD}'),
        ("Icircumflex", '\u{CE}'),
        ("Idieresis", '\u{CF}'),
        ("Ntilde", '\u{D1}'),
        ("Ograve", '\u{D2}'),
        ("Oacute", '\u{D3}'),
        ("Ocircumflex", '\u{D4}'),
        ("Otilde", '\u{D5}'),
        ("Odieresis", '\u{D6}'),
        ("Oslash", '\u{D8}'),
        ("Ugrave", '\u{D9}'),
        ("Uacute", '\u{DA}'),
        ("Ucircumflex", '\u{DB}'),
        ("Udieresis", '\u{DC}'),
        ("Yacute", '\u{DD}'),
    ];
    if name.len() == 1 {
        return name.chars().next().filter(char::is_ascii_alphanumeric);
    }
    if let Some((_, c)) = NAMES.iter().find(|(n, _)| *n == name) {
        return Some(*c);
    }
    let hex = name
        .strip_prefix("uni")
        .or_else(|| name.strip_prefix('u'))?;
    if hex.len() >= 4 && hex.len() <= 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return u32::from_str_radix(&hex[..hex.len().min(6)], 16)
            .ok()
            .and_then(char::from_u32);
    }
    None
}

fn utf16(units: &[u8]) -> String {
    let u: Vec<u16> = units
        .chunks(2)
        .map(|c| u16::from(c[0]) << 8 | u16::from(c.get(1).copied().unwrap_or(0)))
        .collect();
    char::decode_utf16(u)
        .map(|r| r.unwrap_or('\u{FFFD}'))
        .collect()
}

/// Whether a character may stand in the text of a page.
fn printable(c: &char) -> bool {
    matches!(c, '\n' | '\t') || !c.is_control()
}

/// What all character maps together may still take.
struct Room {
    left: usize,
    /// Something of a map was left out.
    short: bool,
}

impl Room {
    fn of(left: usize) -> Room {
        Room { left, short: false }
    }
}

/// Adds the characters `units` for `code`, unless the map or all maps
/// together are full.
fn map_code(map: &mut HashMap<u32, String>, room: &mut Room, code: u32, units: &[u8]) -> bool {
    if map.len() >= MAP_MAX || room.left == 0 {
        room.short = true;
        return false;
    }
    room.short |= units.len() > CODE_TEXT_MAX;
    let units = &units[..units.len().min(CODE_TEXT_MAX)];
    let text: String = utf16(units).chars().filter(printable).collect();
    room.left = room.left.saturating_sub(text.len() + CODE_COST);
    map.insert(code, text);
    true
}

fn code_of(bytes: &[u8]) -> u32 {
    bytes
        .iter()
        .take(4)
        .fold(0u32, |a, &b| a << 8 | u32::from(b))
}

/// Reads a `ToUnicode` map: the characters for the codes of a font.
fn parse_cmap(data: &[u8], map: &mut HashMap<u32, String>, room: &mut Room) -> usize {
    let mut lx = Lex::new(data, 0, false);
    let mut code_len = 0usize;
    while let Some(tok) = lx.value(0) {
        let Obj::Op(op) = tok else { continue };
        match op.as_str() {
            "begincodespacerange" => {
                while let Some(Obj::Str(lo)) = lx.value(0) {
                    code_len = code_len.max(lo.len());
                    if !matches!(lx.value(0), Some(Obj::Str(_))) {
                        break;
                    }
                }
            }
            "beginbfchar" => {
                while let Some(Obj::Str(src)) = lx.value(0) {
                    let Some(Obj::Str(dst)) = lx.value(0) else {
                        break;
                    };
                    map_code(map, room, code_of(&src), &dst);
                }
            }
            "beginbfrange" => {
                while let Some(Obj::Str(lo)) = lx.value(0) {
                    let Some(Obj::Str(hi)) = lx.value(0) else {
                        break;
                    };
                    let (lo, hi) = (code_of(&lo), code_of(&hi));
                    let span = hi.saturating_sub(lo);
                    room.short |= span > RANGE_MAX;
                    let span = span.min(RANGE_MAX);
                    match lx.value(0) {
                        Some(Obj::Str(mut dst)) => {
                            dst.truncate(CODE_TEXT_MAX);
                            for i in 0..=span {
                                let mut u = dst.clone();
                                let n = u.len();
                                if n >= 2 {
                                    let last = u16::from(u[n - 2]) << 8 | u16::from(u[n - 1]);
                                    let v = last.wrapping_add(i as u16);
                                    u[n - 2] = (v >> 8) as u8;
                                    u[n - 1] = (v & 0xFF) as u8;
                                }
                                if !map_code(map, room, lo.saturating_add(i), &u) {
                                    break;
                                }
                            }
                        }
                        Some(Obj::Arr(items)) => {
                            for (i, it) in (0u32..).zip(&items) {
                                if let Obj::Str(dst) = it {
                                    map_code(map, room, lo.saturating_add(i), dst);
                                }
                            }
                        }
                        _ => break,
                    }
                }
            }
            _ => {}
        }
    }
    room.short |= lx.short;
    code_len
}

impl Doc<'_> {
    fn font(&mut self, o: &Obj) -> Option<Rc<Font>> {
        if let Obj::Ref(n) = o {
            if let Some(f) = self.fonts.get(n) {
                return Some(f.clone());
            }
        }
        let dict = self.dict_of(o)?;
        let f = Rc::new(self.build_font(&dict));
        if let Obj::Ref(n) = o {
            if self.fonts.len() < 20_000 {
                self.fonts.insert(*n, f.clone());
            }
        }
        Some(f)
    }

    fn build_font(&mut self, dict: &Dict) -> Font {
        let mut f = Font {
            wide: matches!(dget(dict, "Subtype"), Some(Obj::Name(s)) if s == "Type0"),
            ..Font::default()
        };
        let has_map = match dget(dict, "ToUnicode").cloned() {
            Some(tu) => match self.stream_of(&tu) {
                Some(data) => {
                    let code_len = parse_cmap(&data, &mut f.map, &mut self.maps);
                    if code_len == 1 {
                        f.wide = false;
                    }
                    !f.map.is_empty()
                }
                None => false,
            },
            None => false,
        };
        if f.wide {
            f.opaque = !has_map;
            return f;
        }
        let mut table = win_ansi();
        let enc = dget(dict, "Encoding").map(|e| self.resolve(e));
        let mut diffs: Vec<Obj> = Vec::new();
        match enc {
            Some(Obj::Dict(ed)) => {
                if let Some(Obj::Arr(a)) = dget(&ed, "Differences").map(|x| self.resolve(x)) {
                    diffs = a;
                }
            }
            Some(Obj::Name(_)) | None => {}
            _ => {}
        }
        let mut code = 0usize;
        for item in diffs.iter().take(2048) {
            match item {
                Obj::Num(n) => code = (*n).max(0.0) as usize,
                Obj::Name(g) => {
                    if let Some(slot) = table.get_mut(code) {
                        *slot = glyph(g).filter(printable);
                    }
                    code += 1;
                }
                _ => {}
            }
        }
        f.table = table;
        f.opaque = !has_map;
        f
    }
}

// ---------------------------------------------------------------------------
// Text of a page

struct Reader<'a, 'b> {
    doc: &'b mut Doc<'a>,
    out: String,
    font: Option<Rc<Font>>,
    last_y: Option<f64>,
    unreadable: bool,
    forms: usize,
}

fn num(o: Option<&Obj>) -> Option<f64> {
    match o {
        Some(Obj::Num(n)) => Some(*n),
        _ => None,
    }
}

impl Reader<'_, '_> {
    fn space(&mut self) {
        if !self.out.is_empty() && !self.out.ends_with([' ', '\n']) {
            self.out.push(' ');
        }
    }

    fn newline(&mut self) {
        while self.out.ends_with(' ') {
            self.out.pop();
        }
        if !self.out.is_empty() && !self.out.ends_with('\n') {
            self.out.push('\n');
        }
    }

    fn show(&mut self, bytes: &[u8]) {
        let Some(font) = self.font.clone() else {
            return;
        };
        let room = PAGE_TEXT_MAX.saturating_sub(self.out.len());
        let text = font.decode(bytes, room, &mut self.unreadable);
        self.out.push_str(&text);
        self.doc.partial |= self.out.len() >= PAGE_TEXT_MAX;
    }

    fn run(&mut self, content: &[u8], resources: &Dict, depth: usize) {
        let fonts = match dget(resources, "Font").cloned() {
            Some(f) => self.doc.dict_of(&f).unwrap_or_default(),
            None => Dict::new(),
        };
        let mut cache: HashMap<String, Option<Rc<Font>>> = HashMap::new();
        let mut lx = Lex::new(content, 0, false);
        let mut args: Vec<Obj> = Vec::new();
        let mut ops = 0usize;
        while let Some(tok) = lx.value(0) {
            let Obj::Op(op) = tok else {
                if args.len() < 512 {
                    args.push(tok);
                }
                continue;
            };
            ops += 1;
            if ops.is_multiple_of(512) && self.doc.late() {
                return;
            }
            if self.out.len() >= PAGE_TEXT_MAX {
                return;
            }
            match op.as_str() {
                "BT" => self.last_y = None,
                "ET" => self.newline(),
                "Tf" => {
                    if let Some(Obj::Name(n)) = args.first() {
                        let f = cache
                            .entry(n.clone())
                            .or_insert_with(|| {
                                let o = dget(&fonts, n).cloned()?;
                                self.doc.font(&o)
                            })
                            .clone();
                        self.font = f;
                    }
                }
                "Tj" => {
                    if let Some(Obj::Str(s)) = args.last() {
                        self.show(s);
                    }
                }
                "'" | "\"" => {
                    self.newline();
                    if let Some(Obj::Str(s)) = args.last() {
                        self.show(s);
                    }
                }
                "TJ" => {
                    if let Some(Obj::Arr(items)) = args.last() {
                        for it in items {
                            match it {
                                Obj::Str(s) => self.show(s),
                                Obj::Num(n) if *n < -200.0 => self.space(),
                                _ => {}
                            }
                        }
                    }
                }
                "Td" | "TD" => {
                    let (tx, ty) = (
                        num(args.first()).unwrap_or(0.0),
                        num(args.get(1)).unwrap_or(0.0),
                    );
                    if ty.abs() > 0.01 {
                        self.newline();
                    } else if tx > 0.0 {
                        self.space();
                    }
                }
                "T*" => self.newline(),
                "Tm" => {
                    let y = num(args.get(5));
                    match (self.last_y, y) {
                        (Some(a), Some(b)) if (a - b).abs() > 1.0 => self.newline(),
                        (Some(_), Some(_)) => self.space(),
                        _ => {}
                    }
                    if y.is_some() {
                        self.last_y = y;
                    }
                }
                "BI" => skip_inline_image(&mut lx),
                "Do" => {
                    if let Some(Obj::Name(n)) = args.first() {
                        self.form(n, resources, depth);
                    }
                }
                _ => {}
            }
            args.clear();
        }
        self.doc.partial |= lx.short;
    }

    fn form(&mut self, name: &str, resources: &Dict, depth: usize) {
        if self.doc.late() {
            return;
        }
        let Some(xo) = dget(resources, "XObject").cloned() else {
            return;
        };
        let Some(xd) = self.doc.dict_of(&xo) else {
            return;
        };
        let Some(Obj::Ref(n)) = dget(&xd, name).cloned() else {
            return;
        };
        let Some((Obj::Dict(fd), span)) = self.doc.load(n) else {
            return;
        };
        if !matches!(dget(&fd, "Subtype"), Some(Obj::Name(s)) if s == "Form") {
            return;
        }
        let over = depth >= FORM_DEPTH || self.forms >= FORMS_MAX;
        let known = self.doc.forms.get(&n).copied();
        if known == Some(false) {
            return;
        }
        if over && known == Some(true) {
            self.doc.partial = true;
            return;
        }
        let Some(data) = self.doc.decode(&fd, span) else {
            return;
        };
        // Charts draw each mark with a form that holds no text: those do not
        // count, however many there are.
        let may_show = find(&data, 0, b"BT").is_some() || find(&data, 0, b"Do").is_some();
        self.doc.forms.insert(n, may_show);
        if !may_show {
            return;
        }
        if over {
            self.doc.partial = true;
            return;
        }
        self.forms += 1;
        let res = match dget(&fd, "Resources").cloned() {
            Some(r) => self.doc.dict_of(&r).unwrap_or_default(),
            None => resources.clone(),
        };
        self.newline();
        self.run(&data, &res, depth + 1);
        self.newline();
    }
}

/// Moves past an inline image (`BI` ... `ID` data `EI`).
fn skip_inline_image(lx: &mut Lex<'_>) {
    let d = lx.d;
    let Some(id) = find(d, lx.p, b"ID") else {
        lx.p = d.len();
        return;
    };
    let mut k = id + 2;
    while let Some(e) = find(d, k, b"EI") {
        let before = d[..e].last().is_none_or(|&b| is_ws(b));
        let after = d.get(e + 2).is_none_or(|&b| is_ws(b));
        if before && after {
            lx.p = e + 2;
            return;
        }
        k = e + 2;
    }
    lx.p = d.len();
}

/// Lines without trailing spaces and with no more than one blank line in a row.
fn tidy(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut blank = 0;
    for line in text.lines() {
        let l = line.trim_end();
        if l.trim().is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        out.push_str(l);
        out.push('\n');
    }
    out.trim_matches('\n').to_owned()
}

/// Reads the text of `data` page by page until at least `need` bytes of text
/// are held (or the PDF ends, or a limit is reached). `from` is the file the
/// bytes are from.
pub(crate) fn extract(data: &[u8], need: usize, from: &Path) -> Result<PdfText, PdfError> {
    extract_until(data, need, from, Instant::now() + TIME_MAX)
}

fn extract_until(
    data: &[u8],
    need: usize,
    from: &Path,
    deadline: Instant,
) -> Result<PdfText, PdfError> {
    let (mut doc, object_streams, trailer) = Doc::index(data, from, deadline);
    if trailer.encrypted {
        return Err(PdfError::Encrypted);
    }
    doc.open_object_streams(&object_streams);
    let (pages, capped) = doc.page_list(&trailer);
    if pages.is_empty() {
        return Err(if doc.cut {
            PdfError::TooLong
        } else {
            PdfError::NoPages
        });
    }
    // The resources pages inherit, of the node they were last read from.
    let mut above: (u32, Rc<Dict>) = (0, Rc::default());
    let mut result = PdfText {
        pages: pages.len(),
        // Out of time, there may be more than were found.
        pages_capped: capped || doc.cut,
        text: String::new(),
        done: true,
        partial: false,
        stopped: None,
        any_text: false,
        unreadable: false,
    };
    let mut reader = Reader {
        doc: &mut doc,
        out: String::new(),
        font: None,
        last_y: None,
        unreadable: false,
        forms: 0,
    };
    for (i, (num, inherited)) in pages.iter().enumerate() {
        // Pages of pictures alone never fill a page of the answer: text may
        // follow them, or it is a scan.
        let enough = if result.any_text {
            need.min(TEXT_MAX)
        } else {
            TEXT_MAX
        };
        if result.text.len() >= enough {
            result.done = false;
            if result.text.len() >= TEXT_MAX {
                result.stopped = Some("Galamay reads at most 4 MiB of text from one PDF");
            }
            break;
        }
        // A test can say that the time ran out before a chosen page.
        reader.doc.cut |= crate::fault::at("pdf.page", from).is_err();
        if reader.doc.late() {
            result.done = false;
            result.stopped = Some(STOPPED_LATE);
            break;
        }
        reader.out.clear();
        reader.font = None;
        reader.last_y = None;
        reader.forms = 0;
        let Some((Obj::Dict(page), _)) = reader.doc.load(*num) else {
            reader.doc.partial = true;
            continue;
        };
        let resources = match (dget(&page, "Resources"), inherited) {
            (Some(r), _) => Rc::new(reader.doc.dict_of(r).unwrap_or_default()),
            (None, Some(n)) => {
                if above.0 != *n {
                    above = (*n, Rc::new(reader.doc.resources_of(*n)));
                }
                above.1.clone()
            }
            (None, None) => Rc::default(),
        };
        let mut content: Vec<u8> = Vec::new();
        let parts = match dget(&page, "Contents").cloned() {
            Some(c) => match reader.doc.resolve_keep_ref(&c) {
                Obj::Arr(a) => a,
                other => vec![other],
            },
            None => Vec::new(),
        };
        reader.doc.partial |= parts.len() > PARTS_MAX;
        for part in parts.iter().take(PARTS_MAX) {
            if let Some(mut bytes) = reader.doc.stream_of(part) {
                content.append(&mut bytes);
                content.push(b'\n');
            }
            if content.len() > STREAM_MAX {
                reader.doc.partial = true;
                break;
            }
        }
        reader.run(&content, &resources, 0);
        let page_text = tidy(&reader.out);
        result.text.push_str(&format!("--- page {} ---\n", i + 1));
        if page_text.trim().is_empty() {
            result.text.push_str("(no text on this page)\n\n");
        } else {
            result.any_text = true;
            result.text.push_str(&page_text);
            result.text.push_str("\n\n");
        }
        // The page is not whole, and nothing after it would be.
        if reader.doc.cut || reader.doc.full {
            result.done = false;
            result.stopped = Some(if reader.doc.cut {
                STOPPED_LATE
            } else {
                STOPPED_FULL
            });
            break;
        }
    }
    result.unreadable = reader.unreadable;
    result.partial = doc.partial || doc.maps.short;
    if doc.cut && result.stopped.is_none() {
        // The time ran out at the very last page.
        result.done = false;
        result.stopped = Some(STOPPED_LATE);
    }
    Ok(result)
}

impl Doc<'_> {
    /// The resources of node `n` of the page tree.
    fn resources_of(&mut self, n: u32) -> Dict {
        let Some((Obj::Dict(node), _)) = self.load(n) else {
            return Dict::new();
        };
        dget(&node, "Resources")
            .and_then(|r| self.dict_of(r))
            .unwrap_or_default()
    }

    /// Like [`Doc::resolve`], but a reference to a stream stays a reference
    /// (so the stream can be unpacked), and a reference to an array is
    /// followed.
    fn resolve_keep_ref(&mut self, o: &Obj) -> Obj {
        if let Obj::Ref(n) = o {
            if let Some((Obj::Arr(a), _)) = self.load(*n) {
                return Obj::Arr(a);
            }
        }
        o.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As the program reads it, a file no failure is armed for.
    fn extract(data: &[u8], need: usize) -> Result<PdfText, PdfError> {
        super::extract(data, need, Path::new(""))
    }

    /// A one-font PDF whose pages say `texts`, written by hand.
    pub(crate) fn make(texts: &[&str]) -> Vec<u8> {
        let mut out = b"%PDF-1.4\n".to_vec();
        let n = texts.len();
        let add = |out: &mut Vec<u8>, body: String| {
            out.extend_from_slice(body.as_bytes());
        };
        add(
            &mut out,
            "1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".into(),
        );
        let kids: String = (0..n).map(|i| format!("{} 0 R ", 4 + i * 2)).collect();
        add(
            &mut out,
            format!(
                "2 0 obj\n<< /Type /Pages /Kids [{kids}] /Count {n} /Resources << /Font << /F1 3 0 R >> >> >>\nendobj\n"
            ),
        );
        add(
            &mut out,
            "3 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>\nendobj\n".into(),
        );
        for (i, t) in texts.iter().enumerate() {
            let page = 4 + i * 2;
            let stream = format!("BT /F1 12 Tf 72 700 Td ({t}) Tj ET");
            add(
                &mut out,
                format!(
                    "{page} 0 obj\n<< /Type /Page /Parent 2 0 R /Contents {} 0 R >>\nendobj\n",
                    page + 1
                ),
            );
            add(
                &mut out,
                format!(
                    "{} 0 obj\n<< /Length {} >>\nstream\n{stream}\nendstream\nendobj\n",
                    page + 1,
                    stream.len()
                ),
            );
        }
        add(
            &mut out,
            "trailer\n<< /Root 1 0 R /Size 99 >>\n%%EOF\n".into(),
        );
        out
    }

    #[test]
    fn the_text_of_each_page_is_read_with_its_number() {
        let pdf = make(&["Hello first page", "Second page here"]);
        let r = extract(&pdf, usize::MAX).unwrap();
        assert_eq!(r.pages, 2);
        assert!(r.done && r.any_text);
        assert_eq!(
            r.text,
            "--- page 1 ---\nHello first page\n\n--- page 2 ---\nSecond page here\n\n"
        );
    }

    #[test]
    fn a_pdf_without_text_is_said_to_have_none() {
        let pdf = make(&["", ""]);
        let r = extract(&pdf, usize::MAX).unwrap();
        assert_eq!(r.pages, 2);
        assert!(!r.any_text);
    }

    #[test]
    fn an_encrypted_pdf_is_not_read() {
        let mut pdf = make(&["secret"]);
        let s = String::from_utf8_lossy(&pdf).replace("/Root 1 0 R", "/Root 1 0 R /Encrypt 9 0 R");
        pdf = s.into_bytes();
        assert_eq!(extract(&pdf, usize::MAX).unwrap_err(), PdfError::Encrypted);
    }

    #[test]
    fn garbage_and_truncation_never_panic() {
        let pdf = make(&["alpha", "beta"]);
        for cut in 0..pdf.len() {
            let _ = extract(&pdf[..cut], usize::MAX);
        }
        let junk: Vec<u8> = (0..4000u32).map(|i| (i * 31 % 251) as u8).collect();
        let _ = extract(&junk, usize::MAX);
        assert!(extract(b"%PDF-1.4\n", usize::MAX).is_err());
    }

    #[test]
    fn reading_stops_once_enough_text_is_held() {
        let texts: Vec<String> = (0..500)
            .map(|i| format!("page {i} {}", "word ".repeat(20)))
            .collect();
        let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
        let pdf = make(&refs);
        let r = extract(&pdf, 1000).unwrap();
        assert_eq!(r.pages, 500);
        assert!(!r.done);
        assert!(
            r.text.len() >= 1000 && r.text.len() < 5000,
            "{}",
            r.text.len()
        );
    }

    #[test]
    fn a_cycle_in_the_page_tree_ends() {
        let mut pdf = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_vec();
        pdf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [2 0 R 3 0 R] >>\nendobj\n");
        pdf.extend_from_slice(
            b"3 0 obj\n<< /Type /Pages /Kids [2 0 R] >>\nendobj\ntrailer\n<< /Root 1 0 R >>\n",
        );
        assert_eq!(extract(&pdf, usize::MAX).unwrap_err(), PdfError::NoPages);
    }

    #[test]
    fn a_stream_that_unpacks_huge_is_cut_not_followed() {
        use std::io::Write;
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
        let chunk = vec![b' '; 1 << 20];
        for _ in 0..(STREAM_MAX / (1 << 20) + 8) {
            z.write_all(&chunk).unwrap();
        }
        let packed = z.finish().unwrap();
        assert!(packed.len() < 100_000, "{}", packed.len());
        let mut pdf = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_vec();
        pdf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
        pdf.extend_from_slice(
            b"3 0 obj\n<< /Type /Page /Parent 2 0 R /Contents 4 0 R >>\nendobj\n",
        );
        pdf.extend_from_slice(
            format!(
                "4 0 obj\n<< /Filter /FlateDecode /Length {} >>\nstream\n",
                packed.len()
            )
            .as_bytes(),
        );
        pdf.extend_from_slice(&packed);
        pdf.extend_from_slice(b"\nendstream\nendobj\ntrailer\n<< /Root 1 0 R >>\n");
        let r = extract(&pdf, usize::MAX).unwrap();
        assert!(!r.any_text);
        assert_eq!(r.pages, 1);
    }

    #[test]
    fn a_character_map_gives_the_text_of_a_composite_font() {
        let mut out = b"%PDF-1.4\n".to_vec();
        out.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        out.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
        out.extend_from_slice(
            b"3 0 obj\n<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>\nendobj\n",
        );
        let content = b"BT /F1 12 Tf <00010002> Tj ET";
        out.extend_from_slice(
            format!("4 0 obj\n<< /Length {} >>\nstream\n", content.len()).as_bytes(),
        );
        out.extend_from_slice(content);
        out.extend_from_slice(b"\nendstream\nendobj\n");
        out.extend_from_slice(b"5 0 obj\n<< /Type /Font /Subtype /Type0 /Encoding /Identity-H /ToUnicode 6 0 R >>\nendobj\n");
        let cmap = b"1 begincodespacerange <0000> <FFFF> endcodespacerange 2 beginbfchar <0001> <0048> <0002> <0069> endbfchar";
        out.extend_from_slice(
            format!("6 0 obj\n<< /Length {} >>\nstream\n", cmap.len()).as_bytes(),
        );
        out.extend_from_slice(cmap);
        out.extend_from_slice(b"\nendstream\nendobj\ntrailer\n<< /Root 1 0 R >>\n");
        let r = extract(&out, usize::MAX).unwrap();
        assert!(r.text.contains("Hi"), "{}", r.text);
        // Without the map the text cannot be read, and that is said.
        let s = String::from_utf8_lossy(&out).replace("/ToUnicode 6 0 R", "");
        let r = extract(s.as_bytes(), usize::MAX).unwrap();
        assert!(!r.any_text);
        assert!(r.unreadable);
    }
}

#[cfg(test)]
mod feature_tests {
    use super::*;

    /// As the program reads it, a file no failure is armed for.
    fn extract(data: &[u8], need: usize) -> Result<PdfText, PdfError> {
        super::extract(data, need, Path::new(""))
    }
    use std::io::Write as _;

    /// A PDF of the given objects, numbered from 1, with object 1 the
    /// catalog. `trailer` is what the trailer holds besides `/Root`.
    fn pdf(objects: &[Vec<u8>], trailer: &str) -> Vec<u8> {
        let mut out = b"%PDF-1.5\n".to_vec();
        for (i, body) in objects.iter().enumerate() {
            out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        }
        out.extend_from_slice(format!("trailer\n<< /Root 1 0 R {trailer} >>\n").as_bytes());
        out
    }

    fn o(body: &str) -> Vec<u8> {
        body.as_bytes().to_vec()
    }

    fn stream(dict: &str, data: &[u8]) -> Vec<u8> {
        let mut v = format!("<< /Length {} {dict} >>\nstream\n", data.len()).into_bytes();
        v.extend_from_slice(data);
        v.extend_from_slice(b"\nendstream");
        v
    }

    /// One page with `content` (object 4), the font F1 described by `font`
    /// (object 5) and more objects from number 6.
    fn page(content: Vec<u8>, font: &str, resources: &str, more: Vec<Vec<u8>>) -> Vec<u8> {
        let mut all = vec![
            o("<< /Type /Catalog /Pages 2 0 R >>"),
            o("<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            o(&format!(
                "<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> {resources} >> >>"
            )),
            content,
            o(font),
        ];
        all.extend(more);
        pdf(&all, "")
    }

    const PLAIN: &str = "<< /Type /Font /Subtype /Type1 /Encoding /WinAnsiEncoding >>";

    fn text_of(content: &str) -> String {
        read(&page(stream("", content.as_bytes()), PLAIN, "", vec![]))
    }

    /// The text of the only page, without its heading.
    fn read(data: &[u8]) -> String {
        let r = extract(data, usize::MAX).unwrap();
        r.text
            .strip_prefix("--- page 1 ---\n")
            .unwrap()
            .trim_end()
            .to_string()
    }

    #[test]
    fn the_operators_that_place_text_give_words_and_lines() {
        for (content, text) in [
            (
                "BT /F1 9 Tf (one) Tj 30 0 Td (two) Tj 0 -12 Td (three) Tj ET",
                "one two\nthree",
            ),
            ("BT /F1 9 Tf (a) Tj 0 -9 TD (b) Tj T* (c) Tj ET", "a\nb\nc"),
            ("BT /F1 9 Tf (a) Tj (b) ' 1 2 (c) \" ET", "a\nb\nc"),
            (
                "BT /F1 9 Tf [(Hel) -20 (lo) -300 (there) /x] TJ ET",
                "Hello there",
            ),
            (
                "BT /F1 9 Tf 1 0 0 1 10 700 Tm (a) Tj 1 0 0 1 40 700 Tm (b) Tj 1 0 0 1 10 600 Tm (c) Tj ET",
                "a b\nc",
            ),
            // Nothing to show: no font chosen yet, or a wrong operand.
            (
                "BT (lost) Tj 9 Tf 7 Tj (no) TJ 1 Tm /F9 9 Tf (gone) Tj ET",
                "",
            ),
            (
                "BT /F1 9 Tf % a comment (hidden) Tj\n(shown) Tj ET",
                "shown",
            ),
            (
                "BT /F1 9 Tf (a) Tj ET BI /W 1 ID \x01EIx\x02 EI BT /F1 9 Tf (b) Tj ET",
                "a\nb",
            ),
            ("BT /F1 9 Tf (a) Tj ET BI /W 1 ID \x01\x02 (b) Tj", "a"),
            ("BT /F1 9 Tf (a) Tj ET BI /W 1 (b) Tj", "a"),
        ] {
            let got = text_of(content);
            let got = if got == "(no text on this page)" {
                String::new()
            } else {
                got
            };
            assert_eq!(got, text, "{content:?}");
        }
    }

    #[test]
    fn the_ways_of_writing_a_string_are_read() {
        for (literal, text) in [
            (r"(a\(b\)c\\d)", r"a(b)c\d"),
            (r"(o (nested) p)", "o (nested) p"),
            (r"(\101\102\7x)", "ABx"),
            // The font has no character for a control code.
            (r"(tab\there)", "tabhere"),
            (r"(a\nb)", "ab"),
            (r"(a\r\b\fb\q)", "abq"),
            ("(one\\\ntwo\\\r\nthree\\\rfour)", "onetwothreefour"),
            ("<48 69 2>", "Hi "),
            ("<4a4B>", "JK"),
        ] {
            let got = text_of(&format!("BT /F1 9 Tf {literal} Tj ET"));
            assert_eq!(got, text.trim_end(), "{literal:?}");
        }
    }

    #[test]
    fn damaged_content_ends_without_a_panic() {
        for content in [
            "BT /F1 9 Tf (open",
            "BT /F1 9 Tf (a\\",
            "BT /F1 9 Tf <41",
            "BT /F1 9 Tf [ (a) ",
            "<< /a << /b [ } { >> ) > x",
            "BT /F1 9 Tf (x) Tj ] >> ET",
        ] {
            extract(
                &page(stream("", content.as_bytes()), PLAIN, "", vec![]),
                usize::MAX,
            )
            .unwrap();
        }
        // Nested far too deep, and too many values in one object.
        let deep = "[".repeat(100);
        let many = "0 ".repeat(VALUES_MAX + 1);
        for content in [deep, format!("[{many}]")] {
            extract(
                &page(stream("", content.as_bytes()), PLAIN, "", vec![]),
                usize::MAX,
            )
            .unwrap();
        }
    }

    const SHOW: &[u8] = b"BT /F1 9 Tf (packed) Tj ET";

    fn zlib(data: &[u8]) -> Vec<u8> {
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all(data).unwrap();
        z.finish().unwrap()
    }

    fn hex_of(data: &[u8]) -> Vec<u8> {
        let mut v: Vec<u8> = data
            .iter()
            .flat_map(|b| format!("{b:02x}\n").into_bytes())
            .collect();
        v.push(b'>');
        v
    }

    fn base85(data: &[u8]) -> Vec<u8> {
        let mut out = b"<~".to_vec();
        for chunk in data.chunks(4) {
            let mut four = [0u8; 4];
            four[..chunk.len()].copy_from_slice(chunk);
            let mut v = u32::from_be_bytes(four);
            let mut five = [0u8; 5];
            for slot in five.iter_mut().rev() {
                *slot = (v % 85) as u8 + b'!';
                v /= 85;
            }
            out.extend_from_slice(&five[..chunk.len() + 1]);
            out.push(b' ');
        }
        out.extend_from_slice(b"~>");
        out
    }

    fn filtered(filter: &str, data: &[u8]) -> String {
        let r = extract(
            &page(stream(filter, data), PLAIN, "", vec![o("/FlateDecode")]),
            usize::MAX,
        )
        .unwrap();
        r.text
    }

    #[test]
    fn packed_content_is_unpacked_by_its_filters() {
        let mut runs = vec![(SHOW.len() - 1) as u8];
        runs.extend_from_slice(SHOW);
        runs.extend_from_slice(&[255, b' ', 128]);
        // A raw deflate stream behind two bytes that are no zlib header.
        let mut raw = zlib(SHOW);
        raw[0] = 0;
        raw.truncate(raw.len() - 4);
        for (filter, data) in [
            ("/Filter /FlateDecode", zlib(SHOW)),
            ("/Filter /Fl", raw),
            ("/Filter 6 0 R", zlib(SHOW)),
            ("/Filter [6 0 R 3]", zlib(SHOW)),
            ("/Filter /ASCIIHexDecode", hex_of(SHOW)),
            ("/Filter [/AHx /Fl]", hex_of(&zlib(SHOW))),
            ("/Filter /ASCII85Decode", base85(SHOW)),
            ("/Filter [/A85]", base85(SHOW)),
            ("/Filter /RunLengthDecode", runs.clone()),
            ("/Filter /RL /DecodeParms << /Predictor 1 >>", runs),
            ("/Filter null /DP [null]", SHOW.to_vec()),
        ] {
            let text = filtered(filter, &data);
            assert!(text.contains("packed"), "{filter}: {text}");
        }
        for (filter, data) in [
            ("/Filter /DCTDecode", SHOW.to_vec()),
            ("/Filter 4", SHOW.to_vec()),
            ("/Filter /Fl /DecodeParms << /Predictor 12 >>", zlib(SHOW)),
            ("/Filter /Fl", b"not packed at all".to_vec()),
        ] {
            let text = filtered(filter, &data);
            assert!(text.contains("(no text on this page)"), "{filter}: {text}");
        }
        // Four zero bytes written as one letter, and a run cut short.
        assert_eq!(ascii85(b"z!!"), [0, 0, 0, 0, 0]);
        assert_eq!(run_length(&[5, b'a', b'b']), b"ab");
        assert_eq!(run_length(&[200]), b"");
        assert_eq!(ascii_hex(b"6 1x6>"), b"a`");
    }

    #[test]
    fn the_names_of_an_encodings_differences_give_their_characters() {
        let font = "<< /Type /Font /Subtype /Type1 /Encoding << /Differences [65 /eacute /uni20AC /u1F600 /B /quoteright /nothing /uniXYZW 7 -5 /space 300 /a (x)] >> >>";
        let data = page(
            stream("", b"BT /F1 9 Tf (ABCDEFGH) Tj ET"),
            font,
            "",
            vec![],
        );
        let r = extract(&data, usize::MAX).unwrap();
        assert!(r.text.contains("\u{20AC}\u{1F600}B\u{2019}H"), "{}", r.text);
        assert!(r.unreadable, "a code with no character is said");
    }

    fn mapped(cmap: &str, shown: &str, subtype: &str) -> PdfText {
        let font = format!("<< /Type /Font /Subtype /{subtype} /ToUnicode 6 0 R >>");
        let data = page(
            stream("", format!("BT /F1 9 Tf {shown} Tj ET").as_bytes()),
            &font,
            "",
            vec![stream("", cmap.as_bytes())],
        );
        extract(&data, usize::MAX).unwrap()
    }

    #[test]
    fn a_character_map_gives_single_codes_and_ranges() {
        let cmap = "1 begincodespacerange <0000> <ffff> endcodespacerange \
            1 beginbfchar <0001> <0058> endbfchar \
            2 beginbfrange <0010> <0012> <0061> <0020> <0021> [<0059> <005A> 4] endbfrange";
        let r = mapped(cmap, "<000100100011001200200021 0999>", "Type0");
        assert!(r.text.contains("XabcYZ"), "{}", r.text);
        // One-byte codes: the font is read byte by byte.
        let cmap = "1 begincodespacerange <00> <ff> endcodespacerange \
            1 beginbfchar <41> <00510052> endbfchar 1 beginbfrange <42> <42> <0> endbfrange";
        let r = mapped(cmap, "(AB)", "Type0");
        assert!(r.text.contains("QR"), "{}", r.text);
        // A map that is cut off or wrong ends where it is wrong.
        for cmap in [
            "1 begincodespacerange <00> 3 endcodespacerange",
            "1 beginbfchar <41> 3 endbfchar",
            "1 beginbfrange <41> 3 endbfrange",
            "1 beginbfrange <41> <42> 3 endbfrange",
        ] {
            let r = mapped(cmap, "(AB)", "Type1");
            assert!(r.text.contains("AB"), "{cmap}: {}", r.text);
        }
    }

    #[test]
    fn a_character_map_at_the_top_of_the_codes_does_not_panic() {
        let cmap = "1 beginbfrange <FFFFFFFF> <FFFFFFFF> [<0041> <0042>] endbfrange";
        mapped(cmap, "(A)", "Type1");
    }

    #[test]
    fn a_form_drawn_on_a_page_is_read_with_it() {
        let form = |text: &str, extra: &str| {
            stream(
                &format!("/Subtype /Form {extra}"),
                format!("BT /F1 9 Tf ({text}) Tj ET /In Do").as_bytes(),
            )
        };
        let data = page(
            stream(
                "",
                b"BT /F1 9 Tf (page) Tj ET /Fm Do /Image Do /Missing Do /Bad Do /Broken Do 4 Do",
            ),
            PLAIN,
            "/XObject 6 0 R",
            vec![
                o("<< /Fm 7 0 R /In 9 0 R /Image 8 0 R /Bad 99 0 R /Broken 10 0 R >>"),
                form("first", ""),
                stream("/Subtype /Image", b"xx"),
                // Its own resources name no further form.
                form("inner", "/Resources << /Font << /F1 5 0 R >> >>"),
                stream("/Subtype /Form /Filter /DCTDecode", b"xx"),
            ],
        );
        assert_eq!(read(&data), "page\nfirst\ninner");
        // Without forms in the resources nothing more is drawn.
        for resources in ["", "/XObject 3"] {
            let data = page(
                stream("", b"BT /F1 9 Tf (page) Tj ET /Fm Do"),
                PLAIN,
                resources,
                vec![],
            );
            assert_eq!(read(&data), "page");
        }
    }

    #[test]
    fn objects_packed_in_a_stream_are_found_through_a_cross_reference_stream() {
        let bodies = [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Contents 4 0 R /Resources << /Font << /F1 << /Type /Font >> >> >> >>",
        ];
        let mut head = String::new();
        let mut body = String::new();
        for (i, b) in bodies.iter().enumerate() {
            head.push_str(&format!("{} {} ", i + 1, body.len()));
            body.push_str(b);
            body.push(' ');
        }
        let packed = format!("{head}{body}");
        let mut out = b"%PDF-1.5\n4 0 obj\n".to_vec();
        out.extend(stream("", SHOW));
        out.extend_from_slice(b"\nendobj\n10 0 obj\n");
        out.extend(stream(
            &format!("/Type /ObjStm /N 3 /First {} /Filter /Fl", head.len()),
            &zlib(packed.as_bytes()),
        ));
        out.extend_from_slice(b"\nendobj\n11 0 obj\n");
        out.extend(stream("/Type /XRef /Root 1 0 R", b"x"));
        out.extend_from_slice(b"\nendobj\n");
        // Streams that claim to hold objects and do not say how.
        for (n, dict) in [
            (12, "/Type /ObjStm"),
            (13, "/Type /ObjStm /N 3"),
            (14, "/Type /ObjStm /N 3 /First 4 /Filter /DCTDecode"),
            (15, "/Type /ObjStm /N 3 /First 999999"),
        ] {
            out.extend_from_slice(format!("{n} 0 obj\n").as_bytes());
            out.extend(stream(dict, b"1 0 2 "));
            out.extend_from_slice(b"\nendobj\n");
        }
        assert_eq!(read(&out), "packed");
    }

    #[test]
    fn pages_are_found_with_a_broken_page_tree_or_none() {
        let content = stream("", SHOW);
        let resources = "/Resources << /Font << /F1 5 0 R >> >>";
        // No catalog at all: every object that says it is a page.
        let data = pdf(
            &[
                o("<< /Nothing true >>"),
                o(&format!("<< /Type /Page /Contents 3 0 R {resources} >>")),
                content.clone(),
                o("<< /Type /Page /Contents 7 0 R >>"),
                o(PLAIN),
            ],
            "",
        );
        let r = extract(&data, usize::MAX).unwrap();
        assert_eq!(r.pages, 2);
        assert!(r.text.contains("packed"), "{}", r.text);
        // Kids that are no references, missing, or seen before are passed
        // over; a content list may be an array of its own.
        let data = pdf(
            &[
                o("<< /Type /Catalog /Pages 2 0 R >>"),
                o("<< /Type /Pages /Kids [3 0 R 3 0 R 99 0 R (x)] >>"),
                o(&format!("<< /Type /Page /Contents 6 0 R {resources} >>")),
                content,
                o(PLAIN),
                o("[4 0 R 99 0 R 7]"),
            ],
            "",
        );
        let r = extract(&data, usize::MAX).unwrap();
        assert_eq!(r.pages, 1);
        assert!(r.text.contains("packed"), "{}", r.text);
        // A reference that only leads to itself ends.
        let data = pdf(
            &[
                o("<< /Type /Catalog /Pages 2 0 R >>"),
                o("<< /Kids 3 0 R >>"),
                o("3 0 R"),
            ],
            "",
        );
        assert_eq!(extract(&data, usize::MAX).unwrap().pages, 1);
        assert_eq!(
            extract(&pdf(&[o("<< >>")], ""), usize::MAX).unwrap_err(),
            PdfError::NoPages
        );
    }

    #[test]
    fn numbers_that_look_like_references_and_headers_are_told_apart() {
        // Digits before `obj` that are no object header, and huge numbers.
        let mut data = b"%PDF-1.5\nobj x obj 0 obj 1x 0 obj 9999999999 0 obj 1 obj ".to_vec();
        data.extend(page(
            stream("/N 1.5 /M -2 /K 4294967295 0 R /J .5", SHOW),
            PLAIN,
            "",
            vec![],
        ));
        assert_eq!(read(&data), "packed");
    }

    #[test]
    fn a_page_with_more_text_than_a_page_may_hold_is_cut() {
        let line = "x".repeat(1_000);
        let content = format!("BT /F1 9 Tf {}ET", format!("({line}) Tj ").repeat(1_200));
        let r = extract(
            &page(stream("", content.as_bytes()), PLAIN, "", vec![]),
            usize::MAX,
        )
        .unwrap();
        assert!(r.text.len() < PAGE_TEXT_MAX + 2_000, "{}", r.text.len());
        assert!(r.done);
    }

    #[test]
    fn a_long_pdf_is_read_as_far_as_was_asked() {
        let pages: Vec<String> = (0..40).map(|i| format!("page text {i}")).collect();
        let refs: Vec<&str> = pages.iter().map(String::as_str).collect();
        let data = super::tests::make(&refs);
        let r = extract(&data, 10).unwrap();
        assert!(!r.done && r.stopped.is_none());
        assert_eq!(r.pages, 40);
        assert!(!r.text.contains("page text 39"));
    }

    fn far() -> Instant {
        Instant::now() + Duration::from_secs(600)
    }

    /// Catalog, page tree, one page, its content (object 4) and the font
    /// (object 5); more objects are written after the trailer by the caller.
    fn one_page(content: &[u8]) -> Vec<u8> {
        page(stream("", content), PLAIN, "", vec![])
    }

    fn define(data: &mut Vec<u8>, number: u32, body: &[u8]) {
        data.extend_from_slice(format!("\n{number} 0 obj\n").as_bytes());
        data.extend_from_slice(body);
        data.extend_from_slice(b"\nendobj\n");
    }

    #[test]
    fn what_a_limit_leaves_out_of_a_page_is_said() {
        let after = |first: &str, times: usize| {
            let mut c = first.repeat(times).into_bytes();
            c.extend_from_slice(SHOW);
            extract(&one_page(&c), usize::MAX).unwrap()
        };
        // Each is just within a limit and just over it.
        for (name, first, within, over) in [
            ("values", "1 2 m ", VALUES_MAX / 3 - 10, VALUES_MAX / 3 + 10),
            (
                "text",
                "BT /F1 9 Tf (aaaaaaaaaaaaaaa) Tj ET ",
                1_000,
                PAGE_TEXT_MAX / 15,
            ),
            ("a deep list", "[", 0, DEPTH_MAX + 2),
        ] {
            let r = after(first, within);
            assert!(r.done && !r.partial, "{name}");
            assert!(r.text.contains("packed"), "{name}");
            let r = after(first, over);
            assert!(r.done && r.partial && r.stopped.is_none(), "{name}");
            assert!(!r.text.contains("packed"), "{name}");
        }
    }

    #[test]
    fn what_is_missing_of_one_page_does_not_stop_the_next() {
        let pages = |content: Vec<u8>, name: &str| {
            let mut objects = vec![
                o("<< /Type /Catalog /Pages 2 0 R >>"),
                o("<< /Type /Pages /Kids [3 0 R 5 0 R] /Resources << /Font << /F1 7 0 R >> >> >>"),
                o(&format!("<< /Type /Page /Contents {name} >>")),
                content,
                o("<< /Type /Page /Contents 6 0 R >>"),
                stream("", SHOW),
                o(PLAIN),
            ];
            let mut list = String::from("[");
            for i in 0..PARTS_MAX + 1 {
                list.push_str(&format!("{} 0 R ", 9 + i));
            }
            objects.push(o(&format!("{list}]")));
            objects.extend((0..=PARTS_MAX).map(|_| stream("", b"q Q")));
            extract(&pdf(&objects, ""), usize::MAX).unwrap()
        };
        let whole = pages(stream("", SHOW), "4 0 R");
        assert!(whole.done && !whole.partial);
        assert_eq!(whole.text.matches("packed").count(), 2);
        let large = zlib(&vec![b' '; STREAM_MAX + 1]);
        for (name, r) in [
            ("many parts", pages(stream("", SHOW), "8 0 R")),
            (
                "unpacks to too much",
                pages(stream("/Filter /FlateDecode", &large), "4 0 R"),
            ),
            (
                "a filter it does not know",
                pages(stream("/Filter /LZWDecode", SHOW), "4 0 R"),
            ),
            (
                "too many filters",
                pages(stream("/Filter [/AHx /AHx /AHx /AHx /AHx]", SHOW), "4 0 R"),
            ),
            ("no such page", {
                let data = pdf(
                    &[
                        o("<< /Type /Catalog /Pages 2 0 R >>"),
                        o("<< /Type /Pages /Kids [9 0 R 3 0 R] >>"),
                        o(
                            "<< /Type /Page /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>",
                        ),
                        stream("", SHOW),
                        o(PLAIN),
                    ],
                    "",
                );
                extract(&data, usize::MAX).unwrap()
            }),
        ] {
            assert!(r.text.contains("packed"), "{name}: {}", r.text);
            assert!(r.done && r.stopped.is_none(), "{name}");
            assert!(r.partial, "{name}");
        }
    }

    #[test]
    fn forms_over_the_limit_are_said_to_be_missing_and_pictures_are_not() {
        let with = |kind: &str, times: usize| {
            let data = pdf(
                &[
                    o("<< /Type /Catalog /Pages 2 0 R >>"),
                    o("<< /Type /Pages /Kids [3 0 R] >>"),
                    o(
                        "<< /Type /Page /Contents 4 0 R /Resources << /XObject << /X 5 0 R >> /Font << /F1 6 0 R >> >> >>",
                    ),
                    stream("", "/X Do ".repeat(times).as_bytes()),
                    stream(&format!("/Subtype /{kind}"), SHOW),
                    o(PLAIN),
                ],
                "",
            );
            extract(&data, usize::MAX).unwrap()
        };
        let r = with("Form", FORMS_MAX);
        assert_eq!(
            (r.text.matches("packed").count(), r.partial),
            (FORMS_MAX, false)
        );
        let r = with("Form", FORMS_MAX + 1);
        assert_eq!(
            (r.text.matches("packed").count(), r.partial),
            (FORMS_MAX, true)
        );
        assert!(!with("Image", FORMS_MAX + 1).partial);
    }

    #[test]
    fn marks_drawn_by_forms_without_text_are_no_missing_text() {
        // A chart: its marks, one of them two forms deep, then a label.
        let draws = |marks: &str, inner: &[u8]| {
            let content = format!("{marks}/L Do ");
            let data = pdf(
                &[
                    o("<< /Type /Catalog /Pages 2 0 R >>"),
                    o("<< /Type /Pages /Kids [3 0 R] >>"),
                    o(
                        "<< /Type /Page /Contents 4 0 R /Resources << /XObject << /M 5 0 R /N 6 0 R /L 9 0 R >> /Font << /F1 10 0 R >> >> >>",
                    ),
                    stream("", content.as_bytes()),
                    stream("/Subtype /Form", b"0 0 1 1 re f"),
                    stream(
                        "/Subtype /Form /Resources << /XObject << /N 7 0 R >> >>",
                        b"/N Do",
                    ),
                    stream(
                        "/Subtype /Form /Resources << /XObject << /N 8 0 R >> >>",
                        b"/N Do",
                    ),
                    stream("/Subtype /Form", inner),
                    stream("/Subtype /Form", SHOW),
                    o("<< /Type /Font /Subtype /Type1 /Encoding /WinAnsiEncoding >>"),
                ],
                "",
            );
            extract(&data, usize::MAX).unwrap()
        };
        let r = draws(
            &format!("{}/N Do ", "/M Do ".repeat(5_000)),
            b"0 0 1 1 re f",
        );
        assert!(!r.partial && r.text.contains("packed"), "{}", r.text);
        // Text that deep is not read, and that is said.
        let r = draws("/N Do /N Do ", SHOW);
        assert!(r.partial && r.text.contains("packed"), "{}", r.text);
    }

    #[test]
    fn a_key_without_a_value_does_not_lose_the_dictionary() {
        let data = pdf(
            &[
                o("<< /Type /Catalog /Pages 2 0 R /Dangling >>"),
                o("<< /Type /Pages /Kids [3 0 R] >>"),
                o("<< /Type /Page /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> /Last >>"),
                stream("", SHOW),
                o(PLAIN),
            ],
            "",
        );
        assert_eq!(read(&data), "packed");
    }

    #[test]
    fn a_name_written_with_hash_escapes_is_the_same_name() {
        let data = pdf(
            &[
                o("<< /Type /Catalog /Pages 2 0 R >>"),
                o("<< /Type /Pages /Kids [3 0 R] >>"),
                o(
                    "<< /Type /Page /Contents 4 0 R /Resources << /Font << /F#31 5 0 R /G#zz 5 0 R >> >> >>",
                ),
                stream("", b"BT /F1 9 Tf (one) Tj /G#23zz 9 Tf ( two) Tj ET"),
                o(PLAIN),
            ],
            "",
        );
        assert_eq!(read(&data), "one two");
    }

    #[test]
    fn a_name_is_cut_after_128_bytes_and_the_file_is_still_read() {
        let long = "k".repeat(300);
        let mut lx = Lex::new(long.as_bytes(), 0, false);
        assert_eq!(lx.name().len(), 128);
        let data = pdf(
            &[
                o("<< /Type /Catalog /Pages 2 0 R >>"),
                o("<< /Type /Pages /Kids [3 0 R] >>"),
                o(&format!(
                    "<< /{long} 1 /Type /Page /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>"
                )),
                stream("", SHOW),
                o(PLAIN),
            ],
            "",
        );
        assert_eq!(read(&data), "packed");
    }

    #[test]
    fn a_string_cut_off_by_the_end_of_the_file_does_not_harm_the_rest() {
        let mut data = one_page(SHOW);
        data.extend_from_slice(b"\n9 0 obj\n(cut off\\");
        assert_eq!(read(&data), "packed");
    }

    #[test]
    fn no_string_grows_past_what_a_stream_may_hold() {
        let mut literal = vec![b'a'; STREAM_MAX + 100];
        literal[0] = b'(';
        let mut lx = Lex::new(&literal, 0, false);
        let Some(Obj::Str(s)) = lx.value(0) else {
            panic!("a string");
        };
        assert_eq!(s.len(), STREAM_MAX + 1);
        let hex = vec![b'4'; 2 * STREAM_MAX + 100];
        assert_eq!(ascii_hex(&hex).len(), STREAM_MAX + 1);
    }

    #[test]
    fn what_a_filter_unpacks_is_cut_at_the_stream_limit() {
        let zeros = vec![b'z'; STREAM_MAX / 4 + 100];
        assert_eq!(ascii85(&zeros).len(), STREAM_MAX + 4);
        let runs = [129u8, b'a'].repeat(STREAM_MAX / 128 + 100);
        assert_eq!(run_length(&runs).len(), STREAM_MAX + 128);
        // A last group of five is whole, and a lone last letter says nothing.
        assert_eq!(ascii85(b"!!!!!"), [0, 0, 0, 0]);
        assert_eq!(ascii85(b"!!!!!!"), [0, 0, 0, 0]);
    }

    #[test]
    fn the_line_end_after_stream_and_a_length_elsewhere_are_understood() {
        for head in [
            "<< /Length 26 >>\nstream\r\n",
            "<< /Length 26 >>\nstream\r",
            "<< /Length 6 0 R >>\nstream\r\n",
        ] {
            let mut content = head.as_bytes().to_vec();
            content.extend_from_slice(SHOW);
            content.extend_from_slice(b"\r\nendstream");
            let data = page(content, PLAIN, "", vec![o("26")]);
            assert_eq!(read(&data), "packed", "{head:?}");
        }
    }

    #[test]
    fn an_object_written_again_later_in_the_file_replaces_the_earlier_one() {
        let mut data = one_page(b"BT /F1 9 Tf (before the change) Tj ET");
        define(
            &mut data,
            4,
            &stream("", b"BT /F1 9 Tf (after the change) Tj ET"),
        );
        assert_eq!(read(&data), "after the change");
    }

    /// An object stream that holds objects `numbers`, each with its body.
    fn object_stream(objects: &[(u32, &str)]) -> Vec<u8> {
        let mut head = String::new();
        let mut body = String::new();
        for (n, b) in objects {
            head.push_str(&format!("{n} {} ", body.len()));
            body.push_str(b);
            body.push(' ');
        }
        stream(
            &format!("/Type /ObjStm /N {} /First {}", objects.len(), head.len()),
            format!("{head}{body}").as_bytes(),
        )
    }

    #[test]
    fn a_later_definition_beats_the_one_in_an_object_stream() {
        let mut data = one_page(SHOW);
        define(
            &mut data,
            10,
            &object_stream(&[(5, "<< /Type /Font /Subtype /Type0 >>")]),
        );
        // Without the later definition the font in the stream would win, and
        // its text could not be read.
        assert!(!extract(&data, usize::MAX).unwrap().any_text);
        define(&mut data, 5, PLAIN.as_bytes());
        assert_eq!(read(&data), "packed");
    }

    #[test]
    fn an_object_stream_whose_number_is_used_again_is_passed_over() {
        let mut data = one_page(SHOW);
        define(&mut data, 10, &object_stream(&[(4, "<< /Nothing true >>")]));
        define(&mut data, 10, b"5");
        define(&mut data, 11, b"<< /Type /ObjStm /N 1 /First 4 >>");
        assert_eq!(read(&data), "packed");
    }

    #[test]
    fn the_last_trailer_that_names_a_catalog_counts_however_many_there_are() {
        // Two pages whose order in the tree is the reverse of their numbers.
        let objects = [
            o("<< /Type /Catalog /Pages 2 0 R >>"),
            o("<< /Type /Pages /Kids [5 0 R 3 0 R] >>"),
            o("<< /Type /Page /Contents 4 0 R /Resources << /Font << /F1 7 0 R >> >> >>"),
            stream("", b"BT /F1 9 Tf (low number) Tj ET"),
            o("<< /Type /Page /Contents 6 0 R /Resources << /Font << /F1 7 0 R >> >> >>"),
            stream("", b"BT /F1 9 Tf (high number) Tj ET"),
            o(PLAIN),
        ];
        let body = |trailers: usize| {
            let mut data = b"%PDF-1.5\n".to_vec();
            for (i, body) in objects.iter().enumerate() {
                define(&mut data, i as u32 + 1, body);
            }
            data.extend_from_slice("trailer\n<< >>\n".repeat(trailers).as_bytes());
            data.extend_from_slice(b"trailer\n<< /Root 1 0 R >>\n");
            data
        };
        for trailers in [10, 10_001] {
            let r = extract(&body(trailers), usize::MAX).unwrap();
            assert!(
                r.text.starts_with("--- page 1 ---\nhigh number"),
                "{}",
                r.text
            );
        }
        // Without one, pages come by number.
        let mut data = body(1);
        data.truncate(data.len() - "/Root 1 0 R >>\n".len());
        let r = extract(&data, usize::MAX).unwrap();
        assert!(
            r.text.starts_with("--- page 1 ---\nlow number"),
            "{}",
            r.text
        );
    }

    #[test]
    fn past_its_time_nothing_more_is_read() {
        let mut data = one_page(SHOW);
        define(&mut data, 10, &object_stream(&[(20, "<< /Type /Page >>")]));
        let past = Instant::now();
        let (doc, streams, _) = Doc::index(&data, Path::new(""), past);
        assert!(doc.objs.is_empty() && streams.is_empty());

        let (mut doc, streams, trailers) = Doc::index(&data, Path::new(""), far());
        assert_eq!(streams, [10]);
        doc.deadline = past;
        doc.open_object_streams(&streams);
        assert!(!doc.objs.contains_key(&20));
        // Neither through the page tree nor by looking at every object.
        assert!(doc.page_list(&trailers).0.is_empty());
        assert!(doc.page_list(&Trailer::default()).0.is_empty());
        assert!(doc.cut);

        // A page's content is left in the middle.
        let font = Doc::index(&data, Path::new(""), far()).0.font(&Obj::Ref(5));
        let mut reader = Reader {
            doc: &mut doc,
            out: String::new(),
            font,
            last_y: None,
            unreadable: false,
            forms: 0,
        };
        reader.run("(x) Tj ".repeat(2_000).as_bytes(), &Dict::new(), 0);
        assert_eq!(reader.out.len(), 511);
    }

    #[test]
    fn past_the_most_objects_no_more_are_indexed() {
        let mut data = one_page(b"BT /F1 9 Tf (kept) Tj ET");
        for n in 0..MAX_OBJECTS {
            data.extend_from_slice(format!("{} 0 obj 1 endobj\n", n + 100).as_bytes());
        }
        define(&mut data, 4, &stream("", b"BT /F1 9 Tf (too late) Tj ET"));
        let (mut doc, _, _) = Doc::index(&data, Path::new(""), far());
        // Five objects of the page and the filler up to the limit.
        assert_eq!(doc.objs.len(), MAX_OBJECTS);
        let text = doc.stream_of(&Obj::Ref(4)).unwrap();
        assert!(String::from_utf8_lossy(&text).contains("kept"));
    }

    #[test]
    fn a_page_tree_with_too_many_nodes_is_left_there() {
        let junk = format!("<< /Kids [{}] >>", "9 0 R ".repeat(160_000));
        let data = pdf(
            &[
                o("<< /Type /Catalog /Pages 2 0 R >>"),
                o("<< /Kids [3 0 R 4 0 R 5 0 R 6 0 R] >>"),
                o("<< /Type /Page >>"),
                o(&junk),
                o(&junk),
                o("<< /Type /Page >>"),
            ],
            "",
        );
        let (mut doc, _, trailers) = Doc::index(&data, Path::new(""), far());
        let (pages, capped) = doc.page_list(&trailers);
        let numbers: Vec<u32> = pages.iter().map(|p| p.0).collect();
        assert_eq!(numbers, [3]);
        assert!(capped, "there may be more");
    }

    #[test]
    fn more_pages_than_are_counted_are_said_to_be_at_least_that_many() {
        let many = MAX_PAGES as u32 + 1;
        let kids: String = (0..many).map(|i| format!("{} 0 R ", i + 3)).collect();
        // Once through a page tree, once without one.
        for tree in [true, false] {
            let mut data = b"%PDF-1.5\n".to_vec();
            if tree {
                define(&mut data, 1, b"<< /Type /Catalog /Pages 2 0 R >>");
                define(&mut data, 2, format!("<< /Kids [{kids}] >>").as_bytes());
                data.extend_from_slice(b"trailer\n<< /Root 1 0 R >>\n");
            }
            for i in 0..many {
                define(&mut data, i + 3, b"<</Type/Page>>");
            }
            let (mut doc, _, trailers) = Doc::index(&data, Path::new(""), far());
            let (pages, capped) = doc.page_list(&trailers);
            assert_eq!(pages.len(), MAX_PAGES, "tree: {tree}");
            assert!(capped, "tree: {tree}");
        }
    }

    #[test]
    fn a_character_map_holds_no_more_than_a_hundred_thousand_codes() {
        let cmap = "2 beginbfrange <000000> <00FFFF> <0041> <010000> <01FFFF> <0041> endbfrange \
            1 beginbfchar <030000> <0058> endbfchar \
            1 beginbfrange <040000> <040001> [<0059> <005A>] endbfrange";
        let mut map = HashMap::new();
        parse_cmap(cmap.as_bytes(), &mut map, &mut Room::of(MAPS_MAX));
        assert_eq!(map.len(), 100_000);
        for code in [0x3_0000, 0x4_0000, 0x4_0001] {
            assert!(!map.contains_key(&code), "{code:x}");
        }
    }

    #[test]
    fn a_font_that_cannot_be_loaded_shows_nothing_and_a_broken_one_what_it_can() {
        let shown = |font: &str| {
            let data = page(stream("", SHOW), font, "", vec![]);
            extract(&data, usize::MAX).unwrap()
        };
        // Not a dictionary at all.
        assert!(!shown("42").any_text);
        // A map that is no stream: a simple font keeps its encoding, a
        // composite one has nothing left and that is said.
        let r = shown("<< /Type /Font /Subtype /Type1 /ToUnicode 99 0 R >>");
        assert!(r.text.contains("packed") && !r.unreadable, "{}", r.text);
        let r = shown("<< /Type /Font /Subtype /Type0 /ToUnicode /Identity-H >>");
        assert!(!r.any_text && r.unreadable);
        // An encoding without differences, and one that is nonsense.
        for font in [
            "<< /Type /Font /Encoding << /BaseEncoding /WinAnsiEncoding >> >>",
            "<< /Type /Font /Encoding 7 >>",
        ] {
            assert!(shown(font).text.contains("packed"), "{font}");
        }
    }

    #[test]
    fn no_more_than_twenty_thousand_fonts_are_kept() {
        let mut data = b"%PDF-1.5\n".to_vec();
        for n in 1..=20_001 {
            define(&mut data, n, b"<< /Type /Font >>");
        }
        let (mut doc, _, _) = Doc::index(&data, Path::new(""), far());
        for n in 1..=20_001 {
            assert!(doc.font(&Obj::Ref(n)).is_some(), "{n}");
        }
        assert_eq!(doc.fonts.len(), 20_000);
    }

    #[test]
    fn spaces_come_only_between_words() {
        assert_eq!(
            text_of("BT /F1 9 Tf [-300 (a) -300 -300 (b ) -300 (c)] TJ ET"),
            "a b c"
        );
        // A move that goes back on the same line, and a quote operator with
        // no string.
        assert_eq!(text_of("BT /F1 9 Tf (a) Tj -30 0 Td (b) Tj ET"), "ab");
        assert_eq!(text_of("BT /F1 9 Tf (a) Tj 7 ' (b) Tj ET"), "a\nb");
    }

    #[test]
    fn a_page_takes_no_more_strings_once_it_is_full() {
        let line = "x".repeat(1_000);
        let mut content = format!("BT /F1 9 Tf [{}", format!("({line})").repeat(1_100));
        content.push_str("(never)] TJ ET");
        let got = text_of(&content);
        assert!(!got.contains("never"));
        assert!(got.len() < PAGE_TEXT_MAX + 1_000, "{}", got.len());
    }

    #[test]
    fn line_breaks_and_tabs_of_a_map_are_kept_and_empty_lines_are_joined() {
        let cmap = "3 beginbfchar <41> <000A> <42> <0009> <43> <0001> endbfchar";
        let r = mapped(cmap, "(xAAAAyBCz)", "Type1");
        assert_eq!(r.text, "--- page 1 ---\nx\n\ny\tz\n\n");
    }

    #[test]
    fn operands_without_an_end_are_dropped_and_reading_goes_on() {
        let content = format!(
            "BT /F1 9 Tf (first) {}(junk) Tj (good) Tj ET",
            "0 ".repeat(600)
        );
        assert_eq!(text_of(&content), "good");
    }

    #[test]
    fn no_more_than_fifty_forms_are_drawn_on_one_page() {
        let data = page(
            stream("", "/Fm Do ".repeat(60).as_bytes()),
            PLAIN,
            "/XObject << /Fm 6 0 R >>",
            vec![stream("/Subtype /Form", b"BT /F1 9 Tf (again) Tj ET")],
        );
        assert_eq!(read(&data).matches("again").count(), FORMS_MAX);
    }

    #[test]
    fn two_numbers_are_a_reference_only_when_r_stands_alone() {
        let mut lx = Lex::new(b"[1 0 RG 2 123456 R 5 0 R]", 0, true);
        let Some(Obj::Arr(items)) = lx.value(0) else {
            panic!("an array");
        };
        let seen: Vec<String> = items.iter().map(|i| format!("{i:?}")).collect();
        assert_eq!(
            seen,
            [
                "Num(1.0)",
                "Num(0.0)",
                "Op(\"RG\")",
                "Num(2.0)",
                "Num(123456.0)",
                "Op(\"R\")",
                "Ref(5)"
            ]
        );
    }

    #[test]
    fn all_unpacked_data_together_has_a_limit() {
        let data = page(
            stream("/Filter /Fl", &zlib(SHOW)),
            PLAIN,
            "",
            vec![stream("", SHOW)],
        );
        let (mut doc, _, _) = Doc::index(&data, Path::new(""), far());
        for n in [4, 6] {
            doc.unpacked = 0;
            assert!(doc.stream_of(&Obj::Ref(n)).is_some(), "{n}");
        }
        // Nothing is left for a packed stream.
        doc.unpacked = UNPACKED_MAX;
        assert!(doc.stream_of(&Obj::Ref(4)).is_none());
        // A stream as it stands counts too.
        doc.unpacked = UNPACKED_MAX - 3;
        assert!(doc.stream_of(&Obj::Ref(6)).is_none());
    }

    #[test]
    fn no_part_is_added_once_a_page_is_larger_than_a_stream_may_be() {
        let part = |word: &str| {
            let mut content = format!("BT /F1 9 Tf ({word}) Tj ET").into_bytes();
            content.resize(9 << 20, b' ');
            stream("/Filter /Fl", &zlib(&content))
        };
        let data = pdf(
            &[
                o("<< /Type /Catalog /Pages 2 0 R >>"),
                o("<< /Type /Pages /Kids [3 0 R] >>"),
                o(
                    "<< /Type /Page /Contents [4 0 R 5 0 R 6 0 R] /Resources << /Font << /F1 7 0 R >> >> >>",
                ),
                part("first"),
                part("second"),
                part("third"),
                o(PLAIN),
            ],
            "",
        );
        assert_eq!(read(&data), "first\nsecond");
    }

    #[test]
    fn a_reading_that_takes_too_long_is_stopped_and_said() {
        let data = super::tests::make(&["one", "two", "three"]);
        let from = Path::new("pdf-reading-too-long");
        let _late = crate::fault::arm("pdf.page", from, 1, std::io::ErrorKind::TimedOut);
        let r = super::extract(&data, usize::MAX, from).unwrap();
        assert_eq!(r.pages, 3);
        assert!(!r.done);
        assert_eq!(r.stopped, Some("reading took too long and was stopped"));
        assert!(r.text.starts_with("--- page 1 ---\n"), "{}", r.text);
        assert!(!r.text.contains("two"), "{}", r.text);
    }

    #[test]
    fn the_time_limit_holds_for_trailers_too() {
        let mut data = one_page(SHOW);
        data.extend_from_slice("%trailer<<\n".repeat(2_000).as_bytes());
        let from = Path::new("pdf-trailers");
        // Far more looks at the clock than the few objects of the file take,
        // so only the trailers can have used them up.
        let late = crate::fault::arm("pdf.late", from, 1_000, std::io::ErrorKind::TimedOut);
        assert_eq!(
            super::extract(&data, usize::MAX, from).unwrap_err(),
            PdfError::TooLong
        );
        assert!(late.fired() > 0);
    }

    #[test]
    fn the_time_limit_holds_for_a_list_of_filters_too() {
        let filters = format!("/Filter [{}]", "6 0 R ".repeat(3_000));
        let list = o(&format!("[{}]", "0 ".repeat(199_000)));
        let data = page(stream(&filters, SHOW), PLAIN, "", vec![list]);
        let started = Instant::now();
        let _ = extract(&data, usize::MAX);
        let took = started.elapsed();
        assert!(took < TIME_MAX + Duration::from_secs(4), "{took:?}");
    }

    #[test]
    fn a_page_the_time_ran_out_on_is_never_called_whole() {
        // The only page: what it draws takes longer than there is time for.
        let mut content = b"BT /F1 9 Tf (first) Tj ET ".to_vec();
        content.extend_from_slice("/None Do ".repeat(90_000).as_bytes());
        let junk = o(&format!("<< /Pad [{}] >>", "0 ".repeat(199_000)));
        let data = pdf(
            &[
                o("<< /Type /Catalog /Pages 2 0 R >>"),
                o("<< /Type /Pages /Kids [3 0 R] >>"),
                o(
                    "<< /Type /Page /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> /XObject 6 0 R >> >>",
                ),
                stream("", &content),
                o(PLAIN),
                junk,
            ],
            "",
        );
        let from = Path::new("pdf-late-on-its-page");
        // The time runs out while the page draws.
        let _late = crate::fault::arm("pdf.late", from, 100, std::io::ErrorKind::TimedOut);
        let r = extract_until(&data, usize::MAX, from, far()).unwrap();
        assert!(r.text.contains("first"), "{}", r.text);
        assert!(!r.done);
        assert_eq!(r.stopped, Some(STOPPED_LATE));
    }

    #[test]
    fn a_pdf_that_unpacks_to_more_than_is_unpacked_says_so() {
        let mut content = b"BT /F1 9 Tf (word) Tj ET".to_vec();
        content.resize(15 << 20, b' ');
        let packed = stream("/Filter /Fl", &zlib(&content));
        let kids: String = (0..10).map(|i| format!("{} 0 R ", 10 + 2 * i)).collect();
        let mut data = b"%PDF-1.5\n".to_vec();
        define(&mut data, 1, b"<< /Type /Catalog /Pages 2 0 R >>");
        let tree = format!("<< /Kids [{kids}] /Resources << /Font << /F1 3 0 R >> >> >>");
        define(&mut data, 2, tree.as_bytes());
        define(&mut data, 3, PLAIN.as_bytes());
        for i in 0..10 {
            let page = format!("<< /Type /Page /Contents {} 0 R >>", 11 + 2 * i);
            define(&mut data, 10 + 2 * i, page.as_bytes());
            define(&mut data, 11 + 2 * i, &packed);
        }
        data.extend_from_slice(b"trailer\n<< /Root 1 0 R >>\n");
        let r = extract_until(&data, usize::MAX, Path::new(""), far()).unwrap();
        // Eight times 15 MiB fit; the ninth page is not said to be empty
        // without a word of why.
        assert_eq!(r.text.matches("word").count(), 8);
        assert_eq!((r.pages, r.done), (10, false));
        assert_eq!(r.stopped, Some(STOPPED_FULL));
        assert!(!r.text.contains("page 10"), "{}", r.text);
    }

    #[test]
    fn many_objects_at_one_place_take_no_memory_each() {
        // An object stream of 200 kB in which every number names the same
        // page with the same large resources.
        let object = format!(
            "<< /Type /Page /Resources << /Pad [{}] >> >>",
            "0 ".repeat(90_000)
        );
        let pairs: String = (0..90_000).map(|i| format!("{} 0 ", i + 10)).collect();
        let dict = format!("/Type /ObjStm /N 90000 /First {}", pairs.len());
        let mut data = b"%PDF-1.5\n".to_vec();
        define(
            &mut data,
            1,
            &stream(&dict, format!("{pairs}{object}").as_bytes()),
        );
        let from = Path::new("pdf-objects-at-one-place");
        let (mut doc, streams, trailer) = Doc::index(&data, from, far());
        doc.open_object_streams(&streams);
        assert_eq!(doc.objs.len(), 90_001);
        // A few of the objects are looked at before the time runs out.
        let _late = crate::fault::arm("pdf.late", from, 20, std::io::ErrorKind::TimedOut);
        let (pages, _) = doc.page_list(&trailer);
        assert!(!pages.is_empty());
        assert!(pages.iter().all(|p| p.1.is_none()));
    }

    #[test]
    fn object_streams_name_no_more_objects_than_are_indexed() {
        let part = |from: usize| {
            let pairs: String = (0..99_000).map(|i| format!("{} 0 ", from + i)).collect();
            let dict = format!("/Type /ObjStm /N 99000 /First {}", pairs.len());
            stream(&dict, format!("{pairs}1").as_bytes())
        };
        let mut data = b"%PDF-1.5\n".to_vec();
        for i in 0..5 {
            define(&mut data, i + 1, &part(100 + 99_000 * i as usize));
        }
        let (mut doc, streams, _) = Doc::index(&data, Path::new(""), far());
        doc.open_object_streams(&streams);
        assert_eq!(doc.objs.len(), MAX_OBJECTS);
    }

    #[test]
    fn all_character_maps_together_have_a_limit() {
        let cmap = format!(
            "1 beginbfrange <0000> <FFFF> <{}> endbfrange",
            "0058".repeat(256)
        );
        let mut room = Room::of(100_000);
        let mut first = HashMap::new();
        parse_cmap(cmap.as_bytes(), &mut first, &mut room);
        assert_eq!((room.left, room.short), (0, true));
        assert!((300..400).contains(&first.len()), "{}", first.len());
        let mut second = HashMap::new();
        parse_cmap(cmap.as_bytes(), &mut second, &mut room);
        assert!(second.is_empty());
    }

    #[test]
    fn a_character_map_cannot_make_a_page_larger_than_a_page_may_be() {
        let cmap = format!("1 beginbfchar <41> <{}> endbfchar", "0058".repeat(2_000));
        let r = mapped(&cmap, &format!("({})", "A".repeat(2_000)), "Type1");
        assert!(r.text.len() <= PAGE_TEXT_MAX + 1_000, "{}", r.text.len());
    }

    #[test]
    fn a_range_of_a_character_map_takes_no_more_than_the_text_may_be() {
        let cmap = format!(
            "1 beginbfrange <0000> <03E7> <{}> endbfrange",
            "0058".repeat(5_000)
        );
        let mut map = HashMap::new();
        parse_cmap(cmap.as_bytes(), &mut map, &mut Room::of(MAPS_MAX));
        let held: usize = map.values().map(String::len).sum();
        assert!(held <= TEXT_MAX, "{held}");
    }

    #[test]
    fn the_number_of_an_object_is_found_also_at_the_very_start_of_a_file() {
        for (data, at, number) in [
            (&b"1 0 obj"[..], 4, Some(1)),
            (b" obj", 1, None),
            (b"0 obj", 2, None),
            (b" 0 obj", 3, None),
            (b"x1 0 obj", 5, None),
            (b"1234567890 0 obj", 13, None),
        ] {
            assert_eq!(header_before(data, at), number, "{data:?}");
        }
    }

    #[test]
    fn packed_data_that_is_cut_off_is_unpacked_as_far_as_it_goes() {
        use std::io::Write;
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::none());
        z.write_all(&[b'q'; 400]).unwrap();
        let packed = z.finish().unwrap();
        let some = inflate(&packed[..200], 1000).unwrap();
        assert!(!some.is_empty() && some.len() < 400, "{}", some.len());
        assert!(some.iter().all(|&b| b == b'q'));
        assert_eq!(inflate(b"x", 1000).map(|v| v.len()), Some(0));
    }

    #[test]
    fn a_z_inside_a_group_of_ascii85_is_left_out() {
        assert_eq!(ascii85(b"!!z!!!~>"), ascii85(b"!!!!!~>"));
    }

    #[test]
    fn a_glyph_named_by_a_code_of_the_wrong_length_is_no_character() {
        assert_eq!(glyph("uni0041"), Some('A'));
        assert_eq!(glyph("uni41"), None);
        assert_eq!(glyph("u0000041"), None);
    }

    #[test]
    fn a_picture_in_the_page_whose_data_holds_ei_goes_on_to_the_real_end() {
        assert_eq!(
            text_of("BI /W 1 ID x EIx yz EI BT /F1 9 Tf (after) Tj ET"),
            "after"
        );
    }

    #[test]
    fn a_length_that_cannot_be_right_is_not_believed() {
        for length in ["-1", "999999999"] {
            let mut content = format!("<< /Length {length} >>\nstream\n").into_bytes();
            content.extend_from_slice(SHOW);
            content.extend_from_slice(b"\nendstream");
            assert_eq!(
                read(&page(content, PLAIN, "", vec![])),
                "packed",
                "{length}"
            );
        }
    }

    #[test]
    fn an_object_stream_with_a_count_or_start_below_zero_is_passed_over() {
        for numbers in ["/N -1 /First 4", "/N 1 /First -1"] {
            let mut data = one_page(SHOW);
            define(
                &mut data,
                9,
                &stream(
                    &format!("/Type /ObjStm {numbers}"),
                    b"4 0 (in place of the page)",
                ),
            );
            assert_eq!(read(&data), "packed", "{numbers}");
        }
    }

    #[test]
    fn an_object_stream_past_the_most_objects_is_not_opened() {
        let mut data = one_page(SHOW);
        for n in 0..MAX_OBJECTS {
            data.extend_from_slice(format!("{} 0 obj 1 endobj\n", n + 100).as_bytes());
        }
        define(
            &mut data,
            9,
            &stream("/Type /ObjStm /N 1 /First 4", b"8 0 (held)"),
        );
        let (mut doc, streams, _) = Doc::index(&data, Path::new(""), far());
        doc.open_object_streams(&streams);
        assert!(!doc.objs.contains_key(&8));
    }

    #[test]
    fn past_its_time_nothing_is_unpacked_and_no_page_is_visited() {
        let data = one_page(SHOW);
        let (mut doc, _, trailer) = Doc::index(&data, Path::new(""), far());
        doc.deadline = Instant::now();
        assert!(doc.decode(&Dict::new(), Some((0, 4))).is_none());
        let (pages, _) = doc.page_list(&trailer);
        assert!(pages.is_empty());
        assert!(doc.cut);
    }

    #[test]
    fn a_node_whose_children_do_not_fit_beside_those_waiting_ends_the_walk() {
        let junk = "9 0 R ".repeat(190_000);
        let data = pdf(
            &[
                o("<< /Type /Catalog /Pages 2 0 R >>"),
                // The first child of the root has many of its own, the first
                // of which has as many again.
                o(&format!("<< /Kids [3 0 R {junk}] >>")),
                o(&format!("<< /Kids [{junk}] >>")),
            ],
            "",
        );
        let (mut doc, _, trailer) = Doc::index(&data, Path::new(""), far());
        let (pages, capped) = doc.page_list(&trailer);
        assert!(pages.is_empty());
        assert!(capped);
    }

    #[test]
    fn a_font_stops_once_a_page_has_no_room_left() {
        let mut font = Font {
            wide: true,
            map: HashMap::from([(1, "abcd".to_string())]),
            table: Vec::new(),
            opaque: false,
        };
        let mut unreadable = false;
        assert_eq!(
            font.decode(&[0, 1, 0, 1, 0, 1], 5, &mut unreadable),
            "abcdabcd"
        );
        // A byte below the printable ones says nothing about a font whose
        // text cannot be read.
        font.wide = false;
        font.opaque = true;
        font.map.clear();
        assert_eq!(font.decode(b"\x01", 5, &mut unreadable), "");
        assert!(!unreadable);
        assert_eq!(font.decode(b"a", 5, &mut unreadable), "");
        assert!(unreadable);
        (font.opaque, unreadable) = (false, false);
        assert_eq!(font.decode(b"a", 5, &mut unreadable), "");
        assert!(!unreadable);
    }

    #[test]
    fn past_its_time_the_page_tree_is_not_walked() {
        // The catalog is written in the trailer itself, so nothing has to be
        // loaded before the walk.
        let data = b"%PDF-1.5\n2 0 obj\n<< /Type /Page >>\nendobj\ntrailer\n<< /Root << /Pages 2 0 R >> >>\n";
        let (mut doc, _, trailer) = Doc::index(data, Path::new(""), far());
        assert_eq!(doc.page_list(&trailer).0.len(), 1);
        let (mut doc, _, trailer) = Doc::index(data, Path::new(""), far());
        doc.deadline = Instant::now();
        assert!(doc.page_list(&trailer).0.is_empty());
        assert!(doc.cut);
    }

    #[test]
    fn no_more_than_four_mebibytes_of_text_are_read_from_one_file() {
        let text = "x".repeat(200_000);
        let content = stream("", format!("BT /F1 9 Tf ({text}) Tj ET").as_bytes());
        let kids: String = (0..30).map(|i| format!("{} 0 R ", i + 5)).collect();
        let mut all = vec![
            o("<< /Type /Catalog /Pages 2 0 R >>"),
            o(&format!(
                "<< /Type /Pages /Kids [{kids}] /Resources << /Font << /F1 4 0 R >> >> >>"
            )),
            content,
            o(PLAIN),
        ];
        all.extend((0..30).map(|_| o("<< /Type /Page /Contents 3 0 R >>")));
        let r = extract(&pdf(&all, ""), usize::MAX).unwrap();
        assert!(!r.done);
        assert!(
            r.stopped.is_some_and(|w| w.contains("4 MiB")),
            "{:?}",
            r.stopped
        );
        assert!(r.text.len() < TEXT_MAX + 300_000, "{}", r.text.len());
    }

    #[test]
    fn a_page_tree_larger_than_is_walked_says_there_may_be_more() {
        // Four nodes that name one page so often that it is too many.
        let kids = "7 0 R ".repeat(MAX_PAGE_NODES / 3);
        let node = o(&format!("<< /Type /Pages /Kids [{kids}] >>"));
        let objects = [
            o("<< /Type /Catalog /Pages 2 0 R >>"),
            o("<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R 6 0 R] >>"),
            node.clone(),
            node.clone(),
            node.clone(),
            node,
            o("<< /Type /Page /Contents 8 0 R >>"),
            stream("", SHOW),
        ];
        let data = pdf(&objects, "");
        let read = extract_until(&data, usize::MAX, Path::new("pdf-wide"), far()).unwrap();
        assert_eq!(read.pages, 1);
        assert!(read.pages_capped);
    }

    /// Wherever the reading is when the time runs out, it says so and does
    /// not pass what it has for the whole.
    #[test]
    fn whenever_the_time_runs_out_it_is_said() {
        let packed = format!("8 0 {PLAIN}");
        let objects = [
            o("<< /Type /Catalog /Pages 2 0 R >>"),
            o("<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /Resources 6 0 R >>"),
            o("<< /Type /Page /Parent 2 0 R /Contents 5 0 R >>"),
            o("<< /Type /Page /Parent 2 0 R /Contents 5 0 R >>"),
            stream("", SHOW),
            o("<< /Font << /F1 8 0 R >> >>"),
            stream("/Type /ObjStm /N 1 /First 4", packed.as_bytes()),
        ];
        let data = pdf(&objects, "");
        let from = Path::new("pdf-swept");
        let whole = extract_until(&data, usize::MAX, from, far()).unwrap();
        assert!(whole.done && whole.stopped.is_none());
        assert_eq!(whole.text.matches("packed").count(), 2, "{}", whole.text);
        for looks in 0.. {
            let late = crate::fault::arm("pdf.late", from, looks, std::io::ErrorKind::TimedOut);
            let read = extract_until(&data, usize::MAX, from, far());
            if late.fired() == 0 {
                assert_eq!(read.unwrap().text, whole.text);
                break;
            }
            match read {
                Ok(part) => {
                    assert!(!part.done, "after {looks} looks");
                    assert_eq!(part.stopped, Some(STOPPED_LATE), "after {looks} looks");
                }
                Err(why) => assert_eq!(why, PdfError::TooLong, "after {looks} looks"),
            }
        }
    }
}
