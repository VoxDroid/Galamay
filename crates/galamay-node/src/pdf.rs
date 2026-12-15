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
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Largest PDF Galamay reads, in bytes.
pub(crate) const PDF_MAX_BYTES: u64 = 32 * 1024 * 1024;
/// Most objects indexed.
const MAX_OBJECTS: usize = 400_000;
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
/// Most form XObjects entered from one page, and how deep.
const FORMS_MAX: usize = 50;
const FORM_DEPTH: usize = 2;

/// Why a PDF gives no text.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum PdfError {
    /// It is encrypted.
    Encrypted,
    /// It has no page Galamay can find.
    NoPages,
}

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
}

impl<'a> Lex<'a> {
    fn new(d: &'a [u8], p: usize, refs: bool) -> Self {
        Lex {
            d,
            p,
            budget: VALUES_MAX,
            refs,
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
                while self.d.get(self.p).is_some_and(|&c| is_regular(c)) {
                    self.p += 1;
                }
                if self.p == start {
                    self.p += 1;
                    return Some(Obj::Null);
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
    std::str::from_utf8(&d[k..num_end]).ok()?.parse().ok()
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
    objs: HashMap<u32, Entry>,
    unpacked: usize,
    deadline: Instant,
    stm_cache: HashMap<u32, Rc<Vec<u8>>>,
    fonts: HashMap<u32, Rc<Font>>,
}

impl<'a> Doc<'a> {
    fn late(&self) -> bool {
        Instant::now() >= self.deadline
    }

    /// Finds every `N G obj` and the data of the streams that follow.
    fn index(d: &'a [u8], deadline: Instant) -> (Doc<'a>, Vec<u32>, Vec<Dict>) {
        let mut doc = Doc {
            d,
            objs: HashMap::new(),
            unpacked: 0,
            deadline,
            stm_cache: HashMap::new(),
            fonts: HashMap::new(),
        };
        let mut object_streams = Vec::new();
        let mut trailers: Vec<Dict> = Vec::new();
        let mut i = 0usize;
        let mut count = 0usize;
        while let Some(j) = find(d, i, b"obj") {
            i = j + 3;
            if doc.late() || count >= MAX_OBJECTS {
                break;
            }
            let Some(num) = header_before(d, j) else {
                continue;
            };
            let mut lx = Lex::new(d, j + 3, true);
            let Some(value) = lx.value(0) else { continue };
            let mut stream = None;
            if matches!(value, Obj::Dict(_)) && lx.peek_word(b"stream") {
                let mut s = lx.p + 6;
                if d.get(s) == Some(&13) && d.get(s + 1) == Some(&10) {
                    s += 2;
                } else if matches!(d.get(s), Some(10 | 13)) {
                    s += 1;
                }
                let declared = match &value {
                    Obj::Dict(dd) => match dget(dd, "Length") {
                        Some(Obj::Num(n)) if *n >= 0.0 && *n < d.len() as f64 => Some(*n as usize),
                        _ => None,
                    },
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
                    Some(Obj::Name(t)) if t == "XRef" => trailers.push(dd.clone()),
                    _ => {}
                }
            }
            count += 1;
            let keep = doc.objs.get(&num).is_none_or(|e| e.pos < j);
            if keep {
                doc.objs.insert(
                    num,
                    Entry {
                        loc: Loc::File(j + 3),
                        pos: j,
                        stream,
                    },
                );
            }
        }
        // Trailer dictionaries.
        let mut t = 0usize;
        while let Some(j) = find(d, t, b"trailer") {
            t = j + 7;
            let mut lx = Lex::new(d, t, true);
            if let Some(Obj::Dict(dd)) = lx.value(0) {
                trailers.push(dd);
            }
            if trailers.len() > 10_000 {
                break;
            }
        }
        (doc, object_streams, trailers)
    }

    /// Makes the objects inside object streams known.
    fn open_object_streams(&mut self, streams: &[u32]) {
        for &s in streams {
            if self.late() {
                return;
            }
            let Some(e) = self.objs.get(&s).copied() else {
                continue;
            };
            let Some((Obj::Dict(dict), _)) = self.load(s) else {
                continue;
            };
            let n = match dget(&dict, "N") {
                Some(Obj::Num(n)) if *n >= 0.0 => (*n as usize).min(100_000),
                _ => continue,
            };
            let first = match dget(&dict, "First") {
                Some(Obj::Num(n)) if *n >= 0.0 => *n as usize,
                _ => continue,
            };
            let Some(data) = self.decode(&dict, e.stream) else {
                continue;
            };
            let data = Rc::new(data);
            let mut lx = Lex::new(&data, 0, false);
            let mut pairs = Vec::new();
            for _ in 0..n {
                let (Some(Obj::Num(a)), Some(Obj::Num(b))) = (lx.value(0), lx.value(0)) else {
                    break;
                };
                pairs.push((a as u32, b as usize));
            }
            for (num, off) in pairs {
                let keep = self.objs.get(&num).is_none_or(|x| x.pos < e.pos);
                if keep {
                    self.objs.insert(
                        num,
                        Entry {
                            loc: Loc::InStream {
                                stream: s,
                                at: first.saturating_add(off),
                            },
                            pos: e.pos,
                            stream: None,
                        },
                    );
                }
            }
            self.stm_cache.insert(s, data);
        }
    }

    fn load(&mut self, num: u32) -> Option<(Obj, Option<(usize, usize)>)> {
        let e = self.objs.get(&num).copied()?;
        match e.loc {
            Loc::File(off) => {
                let mut lx = Lex::new(self.d, off, true);
                Some((lx.value(0)?, e.stream))
            }
            Loc::InStream { stream, at } => {
                let data = self.stm_cache.get(&stream)?.clone();
                let mut lx = Lex::new(&data, at, true);
                Some((lx.value(0)?, None))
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
        let mut data = self.d.get(s..e)?.to_vec();
        let filters: Vec<String> = match dget(dict, "Filter").map(|f| self.resolve(f)) {
            None | Some(Obj::Null) => Vec::new(),
            Some(Obj::Name(n)) => vec![n],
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
        for f in filters.iter().take(4) {
            data = match f.as_str() {
                "FlateDecode" | "Fl" => {
                    if self.unpacked >= UNPACKED_MAX {
                        return None;
                    }
                    let max = STREAM_MAX.min(UNPACKED_MAX - self.unpacked);
                    inflate(&data, max)?
                }
                "ASCIIHexDecode" | "AHx" => ascii_hex(&data),
                "ASCII85Decode" | "A85" => ascii85(&data),
                "RunLengthDecode" | "RL" => run_length(&data),
                _ => return None,
            };
        }
        self.unpacked += data.len();
        if self.unpacked > UNPACKED_MAX {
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

    fn catalog_pages(&mut self, trailers: &[Dict]) -> Option<Obj> {
        let root = trailers
            .iter()
            .rev()
            .find_map(|t| dget(t, "Root").cloned())?;
        let cat = self.dict_of(&root)?;
        dget(&cat, "Pages").cloned()
    }

    /// Every page, in order, with the resources it inherits.
    fn page_list(&mut self, trailers: &[Dict]) -> (Vec<(u32, Option<Obj>)>, bool) {
        let mut pages: Vec<(u32, Option<Obj>)> = Vec::new();
        let mut capped = false;
        if let Some(root) = self.catalog_pages(trailers) {
            let mut seen: HashSet<u32> = HashSet::new();
            let mut stack: Vec<(Obj, Option<Obj>)> = vec![(root, None)];
            let mut nodes = 0usize;
            while let Some((node, inherited)) = stack.pop() {
                nodes += 1;
                if nodes > MAX_PAGE_NODES || self.late() {
                    break;
                }
                let Obj::Ref(n) = node else { continue };
                if !seen.insert(n) {
                    continue;
                }
                let Some((Obj::Dict(d), _)) = self.load(n) else {
                    continue;
                };
                let res = dget(&d, "Resources").cloned().or(inherited);
                match dget(&d, "Kids").map(|k| self.resolve(k)) {
                    Some(Obj::Arr(kids)) => {
                        for k in kids.into_iter().rev() {
                            stack.push((k, res.clone()));
                        }
                    }
                    _ => {
                        if pages.len() >= MAX_PAGES {
                            capped = true;
                            break;
                        }
                        pages.push((n, res));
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
    fn decode(&self, s: &[u8], unreadable: &mut bool) -> String {
        let mut out = String::new();
        if self.wide {
            for pair in s.chunks(2) {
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

fn code_of(bytes: &[u8]) -> u32 {
    bytes
        .iter()
        .take(4)
        .fold(0u32, |a, &b| a << 8 | u32::from(b))
}

/// Reads a `ToUnicode` map: the characters for the codes of a font.
fn parse_cmap(data: &[u8], map: &mut HashMap<u32, String>) -> usize {
    const MAP_MAX: usize = 100_000;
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
                    if map.len() < MAP_MAX {
                        map.insert(code_of(&src), utf16(&dst));
                    }
                }
            }
            "beginbfrange" => {
                while let Some(Obj::Str(lo)) = lx.value(0) {
                    let Some(Obj::Str(hi)) = lx.value(0) else {
                        break;
                    };
                    let (lo, hi) = (code_of(&lo), code_of(&hi));
                    let span = hi.saturating_sub(lo).min(65_535);
                    match lx.value(0) {
                        Some(Obj::Str(dst)) => {
                            for i in 0..=span {
                                if map.len() >= MAP_MAX {
                                    break;
                                }
                                let mut u = dst.clone();
                                let n = u.len();
                                if n >= 2 {
                                    let last = u16::from(u[n - 2]) << 8 | u16::from(u[n - 1]);
                                    let v = last.wrapping_add(i as u16);
                                    u[n - 2] = (v >> 8) as u8;
                                    u[n - 1] = (v & 0xFF) as u8;
                                }
                                map.insert(lo + i, utf16(&u));
                            }
                        }
                        Some(Obj::Arr(items)) => {
                            for (i, it) in items.iter().enumerate().take(65_536) {
                                if let Obj::Str(dst) = it {
                                    if map.len() < MAP_MAX {
                                        map.insert(lo + i as u32, utf16(dst));
                                    }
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
                    let code_len = parse_cmap(&data, &mut f.map);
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
                        *slot = glyph(g);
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
        if self.out.len() >= PAGE_TEXT_MAX {
            return;
        }
        let Some(font) = self.font.clone() else {
            return;
        };
        let text = font.decode(bytes, &mut self.unreadable);
        for c in text.chars() {
            if c == '\n' || c == '\t' || !c.is_control() {
                self.out.push(c);
            }
        }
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
            if ops % 512 == 0 && self.doc.late() {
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
                "Do" if depth < FORM_DEPTH && self.forms < FORMS_MAX => {
                    if let Some(Obj::Name(n)) = args.first() {
                        self.form(n, resources, depth);
                    }
                }
                _ => {}
            }
            args.clear();
        }
    }

    fn form(&mut self, name: &str, resources: &Dict, depth: usize) {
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
        self.forms += 1;
        let Some(data) = self.doc.decode(&fd, span) else {
            return;
        };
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
        let before = e == 0 || is_ws(d[e - 1]);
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
/// are held (or the PDF ends, or a limit is reached).
pub(crate) fn extract(data: &[u8], need: usize) -> Result<PdfText, PdfError> {
    let deadline = Instant::now() + TIME_MAX;
    let (mut doc, object_streams, trailers) = Doc::index(data, deadline);
    if trailers.iter().any(|t| dget(t, "Encrypt").is_some()) {
        return Err(PdfError::Encrypted);
    }
    doc.open_object_streams(&object_streams);
    let (pages, capped) = doc.page_list(&trailers);
    if pages.is_empty() {
        return Err(PdfError::NoPages);
    }
    let mut result = PdfText {
        pages: pages.len(),
        pages_capped: capped,
        text: String::new(),
        done: true,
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
        if result.text.len() >= need.min(TEXT_MAX) {
            result.done = false;
            if result.text.len() >= TEXT_MAX {
                result.stopped = Some("Galamay reads at most 4 MiB of text from one PDF");
            }
            break;
        }
        if reader.doc.late() {
            result.done = false;
            result.stopped = Some("reading took too long and was stopped");
            break;
        }
        reader.out.clear();
        reader.font = None;
        reader.last_y = None;
        reader.forms = 0;
        let Some((Obj::Dict(page), _)) = reader.doc.load(*num) else {
            continue;
        };
        let resources = match dget(&page, "Resources")
            .cloned()
            .or_else(|| inherited.clone())
        {
            Some(r) => reader.doc.dict_of(&r).unwrap_or_default(),
            None => Dict::new(),
        };
        let mut content: Vec<u8> = Vec::new();
        let parts = match dget(&page, "Contents").cloned() {
            Some(c) => match reader.doc.resolve_keep_ref(&c) {
                Obj::Arr(a) => a,
                other => vec![other],
            },
            None => Vec::new(),
        };
        for part in parts.iter().take(256) {
            if let Some(mut bytes) = reader.doc.stream_of(part) {
                content.append(&mut bytes);
                content.push(b'\n');
            }
            if content.len() > STREAM_MAX {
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
    }
    result.unreadable = reader.unreadable;
    Ok(result)
}

impl Doc<'_> {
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
