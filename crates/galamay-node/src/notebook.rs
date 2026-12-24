//! Jupyter notebooks (`.ipynb`, nbformat 4) for `notebook.read` and
//! `notebook.edit` (section 6). Nothing here runs a cell or touches the
//! disk: the caller reads the file and writes the result.
//!
//! An edit changes the text of the file as little as it can. The array of
//! cells is found in the text, every cell the edit does not touch is kept
//! byte for byte, and a cell it does touch keeps its other fields, in their
//! order and as they were written. Only the cells array is written again,
//! with the indent the file uses.

use std::collections::HashMap;
use std::marker::PhantomData;

use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};
use serde_json::Value;
use serde_json::value::RawValue;

use crate::text::{bytes, quote, thousands};

/// Most edits in one `notebook.edit`.
pub const EDITS_MAX: usize = 20;
/// Most cells in a notebook Galamay edits.
const CELLS_MAX: usize = 5_000;
/// Most lines of a cell's source one page of `notebook.read` shows.
const SOURCE_LINES_PAGE: usize = 60;
/// Most lines of one output shown.
const OUTPUT_LINES: usize = 8;
/// Longest shown line of an output, in characters.
const OUTPUT_LINE_CHARS: usize = 300;
/// Longest shown line of a cell's source, in characters.
const SOURCE_LINE_CHARS: usize = 500;

/// The type of a cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CellType {
    Code,
    Markdown,
    Raw,
}

impl CellType {
    pub(crate) fn parse(s: &str) -> Option<CellType> {
        match s {
            "code" => Some(CellType::Code),
            "markdown" => Some(CellType::Markdown),
            "raw" => Some(CellType::Raw),
            _ => None,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            CellType::Code => "code",
            CellType::Markdown => "markdown",
            CellType::Raw => "raw",
        }
    }
}

/// One change to the cells of a notebook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CellEdit {
    /// The source of a cell is replaced; the outputs of a code cell go.
    Replace { cell: usize, source: String },
    /// A new cell goes before cell `at` (at the end when `None`).
    Insert {
        at: Option<usize>,
        kind: CellType,
        source: String,
    },
    /// A cell is removed.
    Delete { cell: usize },
    /// A cell moves to become cell `to` of the notebook as it then is.
    Move { cell: usize, to: usize },
    /// A cell changes type.
    SetType { cell: usize, kind: CellType },
}

/// The fields of one JSON object, in the order written, each value as the
/// text it is written with.
struct Fields<'a>(Vec<(String, &'a RawValue)>);

impl<'de: 'a, 'a> Deserialize<'de> for Fields<'a> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V<'a>(PhantomData<&'a ()>);
        impl<'de: 'a, 'a> Visitor<'de> for V<'a> {
            type Value = Fields<'a>;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a JSON object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<Fields<'a>, A::Error> {
                let mut v: Vec<(String, &'a RawValue)> = Vec::new();
                let mut seen: HashMap<String, usize> = HashMap::new();
                while let Some(k) = m.next_key::<String>()? {
                    let r: &'a RawValue = m.next_value()?;
                    // Of a key written twice the last counts, as in Jupyter
                    // and as what is read shows it.
                    if let Some(at) = seen.get(&k) {
                        v[*at].1 = r;
                    } else {
                        seen.insert(k.clone(), v.len());
                        v.push((k, r));
                    }
                }
                Ok(Fields(v))
            }
        }
        d.deserialize_map(V(PhantomData))
    }
}

fn field<'a>(f: &Fields<'a>, key: &str) -> Option<&'a RawValue> {
    f.0.iter().find(|(k, _)| k == key).map(|(_, v)| *v)
}

/// The parsed notebook: its text and where its cells are.
struct Parsed<'a> {
    /// Byte range of the cells array in the text.
    cells_at: std::ops::Range<usize>,
    /// Each cell as written.
    cells: Vec<&'a str>,
    minor: u64,
    /// The text one level of indent is written with (empty when compact).
    unit: String,
}

fn offset_in(text: &str, part: &str) -> usize {
    (part.as_ptr() as usize).saturating_sub(text.as_ptr() as usize)
}

fn parse_notebook(text: &str) -> Result<Parsed<'_>, String> {
    let top: Fields<'_> = serde_json::from_str(text)
        .map_err(|e| format!("The file is not a JSON object ({e}), so it is not a notebook."))?;
    let format = field(&top, "nbformat")
        .and_then(|v| v.get().trim().parse::<u64>().ok())
        .ok_or("This is not a notebook: it has no `nbformat`.")?;
    if format != 4 {
        return Err(format!(
            "This notebook is nbformat {format}. Galamay reads and edits nbformat 4 only."
        ));
    }
    let minor = field(&top, "nbformat_minor")
        .and_then(|v| v.get().trim().parse::<u64>().ok())
        .unwrap_or(0);
    let cells_raw = field(&top, "cells").ok_or("This notebook has no `cells`.")?;
    let cells: Vec<&RawValue> = serde_json::from_str(cells_raw.get())
        .map_err(|_| "The `cells` of this notebook is not a list.".to_string())?;
    let start = offset_in(text, cells_raw.get());
    // The indent: the white space before the `cells` key on its own line.
    let before = &text[..start];
    let key_line = before.rfind('\n').map_or(0, |n| n + 1);
    let unit: String = before[key_line..]
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect();
    Ok(Parsed {
        cells_at: start..start + cells_raw.get().len(),
        cells: cells.iter().map(|c| c.get()).collect(),
        minor,
        unit,
    })
}

fn source_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
        _ => String::new(),
    }
}

fn clip(line: &str, max: usize) -> String {
    let shown = crate::text::shown_str(line);
    if shown.chars().count() > max {
        let cut: String = shown.chars().take(max.saturating_sub(1)).collect();
        format!("{cut}…")
    } else {
        shown
    }
}

/// One output of a code cell, in a line or a few.
fn output_lines(out: &Value) -> Vec<String> {
    let kind = out
        .get("output_type")
        .and_then(Value::as_str)
        .unwrap_or("?");
    let text_block = |head: String, text: &str| -> Vec<String> {
        let all: Vec<&str> = text.lines().collect();
        let mut v = vec![format!("  out {head}, {} lines", all.len())];
        for l in all.iter().take(OUTPUT_LINES) {
            v.push(format!("  > {}", clip(l, OUTPUT_LINE_CHARS)));
        }
        if all.len() > OUTPUT_LINES {
            v.push(format!("  > … {} more lines", all.len() - OUTPUT_LINES));
        }
        v
    };
    match kind {
        "stream" => text_block(
            format!(
                "stream {}",
                out.get("name").and_then(Value::as_str).unwrap_or("?")
            ),
            &source_text(out.get("text").unwrap_or(&Value::Null)),
        ),
        "error" => vec![format!(
            "  out error {}: {}",
            clip(out.get("ename").and_then(Value::as_str).unwrap_or("?"), 80),
            clip(out.get("evalue").and_then(Value::as_str).unwrap_or(""), 200)
        )],
        "execute_result" | "display_data" => {
            let mut v = Vec::new();
            let Some(data) = out.get("data").and_then(Value::as_object) else {
                return vec![format!("  out {kind}, no data")];
            };
            for (mime, val) in data {
                if mime == "text/plain" {
                    v.extend(text_block(kind.to_string(), &source_text(val)));
                } else {
                    let size = match val {
                        Value::String(s)
                            if mime.starts_with("image/") && mime != "image/svg+xml" =>
                        {
                            (s.trim().len() / 4) * 3
                        }
                        other => source_text(other).len(),
                    };
                    v.push(format!(
                        "  out {kind} {} ({}, not shown)",
                        clip(mime, 60),
                        bytes(size as u64)
                    ));
                }
            }
            if v.is_empty() {
                v.push(format!("  out {kind}, no data"));
            }
            v
        }
        other => vec![format!("  out {}", clip(other, 40))],
    }
}

/// One cell as `notebook.read` shows it. `all` shows its whole source.
fn cell_block(i: usize, cell: &Value, all: bool) -> String {
    let kind = cell.get("cell_type").and_then(Value::as_str).unwrap_or("?");
    let mut head = format!("[{i}] {}", clip(kind, 20));
    if kind == "code" {
        match cell.get("execution_count").and_then(Value::as_u64) {
            Some(n) => head.push_str(&format!(" (run {n})")),
            None => head.push_str(" (not run)"),
        }
    }
    let src = source_text(cell.get("source").unwrap_or(&Value::Null));
    let lines: Vec<&str> = src.lines().collect();
    let mut out = vec![head];
    let shown = if all {
        lines.len()
    } else {
        lines.len().min(SOURCE_LINES_PAGE)
    };
    for l in &lines[..shown] {
        out.push(format!("| {}", clip(l, SOURCE_LINE_CHARS)));
    }
    if shown < lines.len() {
        out.push(format!(
            "| … {} more lines; notebook.read with cell: {i} shows all of it",
            lines.len() - shown
        ));
    }
    if let Some(outputs) = cell.get("outputs").and_then(Value::as_array) {
        for o in outputs {
            out.extend(output_lines(o));
        }
    }
    out.join("\n")
}

/// `notebook.read`: the cells of a notebook, a page at a time from cell
/// `offset`, or one cell in full. `name` is the path as shown.
pub(crate) fn read(
    text: &str,
    name: &str,
    offset: u64,
    cell: Option<u64>,
) -> Result<String, String> {
    let nb: Value = serde_json::from_str(text)
        .map_err(|e| format!("{name} is not valid JSON ({e}), so it is not a notebook."))?;
    let parsed = parse_notebook(text)?;
    // The list `parse_notebook` found.
    let cells = nb
        .get("cells")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let total = cells.len() as u64;
    let language = nb
        .pointer("/metadata/language_info/name")
        .or_else(|| nb.pointer("/metadata/kernelspec/language"))
        .and_then(Value::as_str)
        .map(|l| format!(", language {}", clip(l, 30)))
        .unwrap_or_default();
    let head = format!(
        "{name}: a notebook, nbformat 4.{}, {} cells{language}. Cells are numbered from 0. Lines starting with | are a cell's source; > lines are its outputs; neither is part of the file.",
        parsed.minor,
        thousands(total)
    );
    if let Some(c) = cell {
        let Some(v) = cells.get(usize::try_from(c).unwrap_or(usize::MAX)) else {
            return Err(format!(
                "{name} has {} cells, so there is no cell {c}; cells go from 0 to {}.",
                thousands(total),
                total.saturating_sub(1)
            ));
        };
        let mut block = cell_block(c as usize, v, true);
        let room = crate::tools::RESULT_BODY_CHARS.saturating_sub(head.chars().count() + 120);
        if block.chars().count() > room {
            block = block.chars().take(room).collect();
            block.push_str("\n… the rest of this cell does not fit in one result");
        }
        return Ok(format!("{head}\n{block}"));
    }
    if total == 0 {
        return Ok(format!("{head}\nIt has no cells."));
    }
    if offset >= total {
        return Err(format!(
            "Offset {offset} is past the end: the notebook has {} cells, so offsets go from 0 to {}.",
            thousands(total),
            total - 1
        ));
    }
    let blocks: Vec<String> = cells
        .iter()
        .enumerate()
        .skip(offset as usize)
        .map(|(i, c)| cell_block(i, c, false))
        .collect();
    let tail_for = |next: u64| {
        format!("There are more: call notebook.read with \"offset\": {next} for the next cells.")
    };
    let room = crate::find::page_room(&head, &tail_for(total), &[]);
    let (page, n) = crate::find::fill_page(&blocks, room);
    let next = offset + n as u64;
    let tail = (next < total).then(|| tail_for(next));
    let mut body = crate::find::join_page(&head, &page, &[], tail.as_deref());
    // A cell larger than a page is cut: ask for it alone.
    if body.chars().count() > crate::tools::RESULT_BODY_CHARS {
        body = body
            .chars()
            .take(crate::tools::RESULT_BODY_CHARS - 80)
            .collect();
        body.push_str("\n… cut; ask for one cell with the cell argument to see it");
    }
    Ok(body)
}

// ---- editing ----------------------------------------------------------------

/// A cell while it is edited: its fields in order, each value as the text
/// it is written with, and the original text while nothing changed.
struct Cell {
    original: Option<String>,
    fields: Vec<(String, String)>,
}

impl Cell {
    fn kind(&self) -> Option<String> {
        self.get("cell_type")
            .and_then(|t| serde_json::from_str::<String>(t).ok())
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// Sets a field (in place, or at its place in alphabetical order when it
    /// is new, as Jupyter writes keys) and forgets the original text.
    fn set(&mut self, key: &str, value: String) {
        self.original = None;
        if let Some(f) = self.fields.iter_mut().find(|(k, _)| k == key) {
            f.1 = value;
        } else {
            let at = self
                .fields
                .iter()
                .position(|(k, _)| k.as_str() > key)
                .unwrap_or(self.fields.len());
            self.fields.insert(at, (key.to_string(), value));
        }
    }

    fn remove(&mut self, key: &str) {
        let n = self.fields.len();
        self.fields.retain(|(k, _)| k != key);
        if self.fields.len() != n {
            self.original = None;
        }
    }
}

fn load_cell(raw: &str) -> Result<Cell, String> {
    let f: Fields<'_> = serde_json::from_str(raw).map_err(|_| "A cell is not an object.")?;
    Ok(Cell {
        original: Some(raw.to_string()),
        fields: f
            .0
            .into_iter()
            .map(|(k, v)| (k, v.get().to_string()))
            .collect(),
    })
}

/// `value` written as JSON with `unit` as the indent and the whole text
/// shifted `depth` levels in (its first line is not).
fn json_at(value: &Value, unit: &str, depth: usize) -> String {
    let text = if unit.is_empty() {
        serde_json::to_string(value).unwrap_or_default()
    } else {
        let mut buf = Vec::new();
        let fmt = serde_json::ser::PrettyFormatter::with_indent(unit.as_bytes());
        let mut ser = serde_json::Serializer::with_formatter(&mut buf, fmt);
        serde::Serialize::serialize(value, &mut ser)
            .ok()
            .and_then(|()| String::from_utf8(buf).ok())
            .unwrap_or_default()
    };
    if unit.is_empty() {
        return text;
    }
    text.replace('\n', &format!("\n{}", unit.repeat(depth)))
}

/// The source of a cell as the JSON of its `source` field: a list of lines,
/// each with its line break but the last.
fn source_value(src: &str) -> Value {
    Value::Array(
        src.split_inclusive('\n')
            .map(|l| Value::String(l.to_string()))
            .collect(),
    )
}

fn new_id(taken: &[String], seed: &str) -> String {
    let mut n = 0u32;
    loop {
        let h = crate::hash::hash_bytes(format!("{seed}:{n}").as_bytes());
        let id = h[..8].to_string();
        if !taken.contains(&id) {
            return id;
        }
        n += 1;
    }
}

fn new_cell(kind: CellType, source: &str, id: Option<String>, unit: &str) -> Cell {
    let j = |v: Value| json_at(&v, unit, 3);
    let mut fields: Vec<(String, String)> = vec![(
        "cell_type".into(),
        Value::String(kind.as_str().into()).to_string(),
    )];
    if kind == CellType::Code {
        fields.push(("execution_count".into(), "null".into()));
    }
    if let Some(id) = id {
        fields.push(("id".into(), Value::String(id).to_string()));
    }
    fields.push(("metadata".into(), "{}".into()));
    if kind == CellType::Code {
        fields.push(("outputs".into(), "[]".into()));
    }
    fields.push(("source".into(), j(source_value(source))));
    Cell {
        original: None,
        fields,
    }
}

fn cell_text(c: &Cell, unit: &str) -> String {
    if let Some(o) = &c.original {
        return o.clone();
    }
    if unit.is_empty() {
        let body: Vec<String> = c
            .fields
            .iter()
            .map(|(k, v)| format!("{}:{}", Value::String(k.clone()), v))
            .collect();
        return format!("{{{}}}", body.join(","));
    }
    let pad2 = unit.repeat(2);
    let pad3 = unit.repeat(3);
    let body: Vec<String> = c
        .fields
        .iter()
        .map(|(k, v)| format!("{pad3}{}: {}", Value::String(k.clone()), v))
        .collect();
    format!("{{\n{}\n{pad2}}}", body.join(",\n"))
}

fn array_text(cells: &[Cell], unit: &str) -> String {
    if cells.is_empty() {
        return "[]".into();
    }
    if unit.is_empty() {
        let parts: Vec<String> = cells.iter().map(|c| cell_text(c, unit)).collect();
        return format!("[{}]", parts.join(","));
    }
    let pad2 = unit.repeat(2);
    let parts: Vec<String> = cells
        .iter()
        .map(|c| format!("{pad2}{}", cell_text(c, unit)))
        .collect();
    format!("[\n{}\n{unit}]", parts.join(",\n"))
}

fn check_index(n: usize, i: usize, what: &str, edit: usize) -> Result<(), String> {
    if i >= n {
        return Err(format!(
            "Edit {edit}: there is no cell {i} to {what}; the notebook has {n} cells then, numbered from 0."
        ));
    }
    Ok(())
}

/// What an edit of a notebook did, for the result.
#[derive(Debug)]
pub(crate) struct Edited {
    pub text: String,
    pub cells_before: usize,
    pub cells_after: usize,
}

/// Applies `edits` in order to the notebook `text`; each edit sees the
/// cells as the ones before it left them. The result is checked to be a
/// notebook again.
pub(crate) fn edit(text: &str, edits: &[CellEdit]) -> Result<Edited, String> {
    let parsed = parse_notebook(text)?;
    if parsed.cells.len() > CELLS_MAX {
        return Err(format!(
            "This notebook has more than {} cells, more than Galamay edits.",
            thousands(CELLS_MAX as u64)
        ));
    }
    let unit = parsed.unit.clone();
    let mut cells: Vec<Cell> = parsed
        .cells
        .iter()
        .map(|c| load_cell(c))
        .collect::<Result<_, _>>()?;
    let mut ids: Vec<String> = cells
        .iter()
        .filter_map(|c| c.get("id"))
        .filter_map(|t| serde_json::from_str::<String>(t).ok())
        .collect();
    let cells_before = cells.len();
    for (k, e) in edits.iter().enumerate() {
        let n = k + 1;
        match e {
            CellEdit::Replace { cell, source } => {
                check_index(cells.len(), *cell, "replace", n)?;
                let c = &mut cells[*cell];
                // The source is written the way the cell had it.
                let as_text = c
                    .get("source")
                    .is_some_and(|s| s.trim_start().starts_with('"'));
                let value = if as_text {
                    Value::String(source.clone())
                } else {
                    source_value(source)
                };
                c.set("source", json_at(&value, &unit, 3));
                if c.kind().as_deref() == Some("code") {
                    c.set("outputs", "[]".into());
                    c.set("execution_count", "null".into());
                }
            }
            CellEdit::Insert { at, kind, source } => {
                let at = at.unwrap_or(cells.len());
                if at > cells.len() {
                    return Err(format!(
                        "Edit {n}: cannot insert before cell {at}; the notebook has {} cells then, so the place is 0 to {}.",
                        cells.len(),
                        cells.len()
                    ));
                }
                if cells.len() >= CELLS_MAX {
                    return Err(format!(
                        "Edit {n}: the notebook would have more than {} cells.",
                        thousands(CELLS_MAX as u64)
                    ));
                }
                let id = (parsed.minor >= 5).then(|| {
                    let id = new_id(&ids, &format!("{at}:{}:{}", cells.len(), source.len()));
                    ids.push(id.clone());
                    id
                });
                cells.insert(at, new_cell(*kind, source, id, &unit));
            }
            CellEdit::Delete { cell } => {
                check_index(cells.len(), *cell, "delete", n)?;
                cells.remove(*cell);
            }
            CellEdit::Move { cell, to } => {
                check_index(cells.len(), *cell, "move", n)?;
                if *to >= cells.len() {
                    return Err(format!(
                        "Edit {n}: cannot move a cell to place {to}; the notebook has {} cells, so the places are 0 to {}.",
                        cells.len(),
                        cells.len() - 1
                    ));
                }
                let c = cells.remove(*cell);
                cells.insert(*to, c);
            }
            CellEdit::SetType { cell, kind } => {
                check_index(cells.len(), *cell, "change", n)?;
                let c = &mut cells[*cell];
                if c.kind().as_deref() == Some(kind.as_str()) {
                    continue;
                }
                c.set("cell_type", Value::String(kind.as_str().into()).to_string());
                if *kind == CellType::Code {
                    c.remove("attachments");
                    c.set("execution_count", "null".into());
                    c.set("outputs", "[]".into());
                } else {
                    c.remove("execution_count");
                    c.remove("outputs");
                }
            }
        }
    }
    let new_array = array_text(&cells, &unit);
    let mut out = String::with_capacity(text.len());
    out.push_str(&text[..parsed.cells_at.start]);
    out.push_str(&new_array);
    out.push_str(&text[parsed.cells_at.end..]);
    // The result must be a notebook with the cells the edits left.
    let left = serde_json::from_str::<Value>(&out)
        .ok()
        .and_then(|v| v.get("cells").and_then(Value::as_array).map(Vec::len));
    if left != Some(cells.len()) {
        return Err("The edited notebook would not be valid JSON. Nothing was changed.".into());
    }
    Ok(Edited {
        text: out,
        cells_before,
        cells_after: cells.len(),
    })
}

/// The `edits` argument of `notebook.edit`: 1 to [`EDITS_MAX`] objects
/// `{op, cell?, source?, type?, to?}`.
pub(crate) fn parse_edits(v: Option<&Value>) -> Result<Vec<CellEdit>, String> {
    let shape = format!(
        "Argument `edits` of notebook.edit must be a list of 1 to {EDITS_MAX} objects, each {{\"op\": \"replace\", \"insert\", \"delete\", \"move\" or \"type\", ...}}."
    );
    let Some(Value::Array(items)) = v else {
        return Err(shape);
    };
    if items.is_empty() || items.len() > EDITS_MAX {
        return Err(shape);
    }
    let mut out = Vec::with_capacity(items.len());
    for (k, item) in items.iter().enumerate() {
        let n = k + 1;
        let Value::Object(m) = item else {
            return Err(shape);
        };
        let op = m.get("op").and_then(Value::as_str).ok_or_else(|| {
            format!("Edit {n} of notebook.edit needs `op`: replace, insert, delete, move or type.")
        })?;
        let allowed: &[&str] = match op {
            "replace" => &["op", "cell", "source"],
            "insert" => &["op", "cell", "type", "source"],
            "delete" => &["op", "cell"],
            "move" => &["op", "cell", "to"],
            "type" => &["op", "cell", "type"],
            other => {
                return Err(format!(
                    "Edit {n} of notebook.edit has the unknown op {}. The ops are replace, insert, delete, move and type.",
                    quote(other, 20)
                ));
            }
        };
        if let Some(extra) = m.keys().find(|k| !allowed.contains(&k.as_str())) {
            return Err(format!(
                "Edit {n} (op {op}) has no field `{}`. Its fields are: {}.",
                quote(extra, 40),
                allowed.join(", ")
            ));
        }
        let index = |key: &str| -> Result<usize, String> {
            m.get(key)
                .and_then(Value::as_u64)
                .and_then(|v| usize::try_from(v).ok())
                .filter(|v| *v < CELLS_MAX * 2)
                .ok_or_else(|| format!("Edit {n} (op {op}) needs `{key}`: a cell number from 0."))
        };
        let source = || -> Result<String, String> {
            match m.get("source") {
                None | Some(Value::Null) => Ok(String::new()),
                Some(Value::String(s)) => Ok(s.clone()),
                _ => Err(format!("Edit {n} (op {op}): `source` must be text.")),
            }
        };
        let kind = |default: Option<CellType>| -> Result<CellType, String> {
            match m.get("type") {
                None | Some(Value::Null) => default.ok_or_else(|| {
                    format!("Edit {n} (op {op}) needs `type`: code, markdown or raw.")
                }),
                Some(Value::String(s)) => CellType::parse(s).ok_or_else(|| {
                    format!("Edit {n} (op {op}): `type` must be code, markdown or raw.")
                }),
                _ => Err(format!("Edit {n} (op {op}): `type` must be text.")),
            }
        };
        out.push(match op {
            "replace" => {
                if m.get("source").is_none() {
                    return Err(format!("Edit {n} (op replace) needs `source`."));
                }
                CellEdit::Replace {
                    cell: index("cell")?,
                    source: source()?,
                }
            }
            "insert" => CellEdit::Insert {
                at: match m.get("cell") {
                    None | Some(Value::Null) => None,
                    Some(_) => Some(index("cell")?),
                },
                kind: kind(Some(CellType::Code))?,
                source: source()?,
            },
            "delete" => CellEdit::Delete {
                cell: index("cell")?,
            },
            "move" => CellEdit::Move {
                cell: index("cell")?,
                to: index("to")?,
            },
            _ => CellEdit::SetType {
                cell: index("cell")?,
                kind: kind(None)?,
            },
        });
    }
    let size: usize = out
        .iter()
        .map(|e| match e {
            CellEdit::Replace { source, .. } | CellEdit::Insert { source, .. } => source.len(),
            _ => 0,
        })
        .sum();
    if size > crate::tools::WRITE_MAX {
        return Err(format!(
            "The edits for notebook.edit are too large (at most {} bytes in all are accepted).",
            thousands(crate::tools::WRITE_MAX as u64)
        ));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NB: &str = concat!(
        "{\n",
        " \"cells\": [\n",
        "  {\n",
        "   \"cell_type\": \"markdown\",\n",
        "   \"id\": \"aaaaaaaa\",\n",
        "   \"metadata\": {},\n",
        "   \"source\": [\n",
        "    \"# Title\\n\",\n",
        "    \"text\"\n",
        "   ]\n",
        "  },\n",
        "  {\n",
        "   \"cell_type\": \"code\",\n",
        "   \"execution_count\": 3,\n",
        "   \"id\": \"bbbbbbbb\",\n",
        "   \"metadata\": {\"tags\": [\"keep\"]},\n",
        "   \"outputs\": [\n",
        "    {\n",
        "     \"name\": \"stdout\",\n",
        "     \"output_type\": \"stream\",\n",
        "     \"text\": [\n",
        "      \"hello\\n\"\n",
        "     ]\n",
        "    },\n",
        "    {\n",
        "     \"data\": {\n",
        "      \"image/png\": \"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGNgYGD4DwABBAEAwS2OUAAAAABJRU5ErkJggg==\",\n",
        "      \"text/plain\": [\n",
        "       \"<Figure>\"\n",
        "      ]\n",
        "     },\n",
        "     \"metadata\": {},\n",
        "     \"output_type\": \"display_data\"\n",
        "    }\n",
        "   ],\n",
        "   \"source\": [\n",
        "    \"print('hello')\"\n",
        "   ]\n",
        "  }\n",
        " ],\n",
        " \"metadata\": {\n",
        "  \"kernelspec\": {\n",
        "   \"display_name\": \"Python 3\",\n",
        "   \"language\": \"python\",\n",
        "   \"name\": \"python3\"\n",
        "  }\n",
        " },\n",
        " \"nbformat\": 4,\n",
        " \"nbformat_minor\": 5\n",
        "}\n"
    );

    fn cells_of(text: &str) -> Vec<Value> {
        let v: Value = serde_json::from_str(text).unwrap();
        v["cells"].as_array().unwrap().clone()
    }

    #[test]
    fn reading_shows_cells_and_summarises_outputs() {
        let body = read(NB, "a.ipynb", 0, None).unwrap();
        assert!(
            body.contains("nbformat 4.5, 2 cells, language python"),
            "{body}"
        );
        assert!(body.contains("[0] markdown\n| # Title\n| text"), "{body}");
        assert!(
            body.contains("[1] code (run 3)\n| print('hello')"),
            "{body}"
        );
        assert!(
            body.contains("  out stream stdout, 1 lines\n  > hello"),
            "{body}"
        );
        assert!(
            body.contains("  out display_data image/png (72 bytes, not shown)"),
            "{body}"
        );
        assert!(body.contains("  > <Figure>"), "{body}");
        assert!(!body.contains("iVBOR"), "an image is never dumped: {body}");
        // One cell, and a cell past the end.
        let one = read(NB, "a.ipynb", 0, Some(1)).unwrap();
        assert!(one.contains("[1] code") && !one.contains("[0]"), "{one}");
        assert!(
            read(NB, "a.ipynb", 0, Some(2))
                .unwrap_err()
                .contains("no cell 2")
        );
        assert!(
            read(NB, "a.ipynb", 5, None)
                .unwrap_err()
                .contains("past the end")
        );
    }

    #[test]
    fn reading_pages_through_many_cells() {
        let cells: Vec<Value> = (0..400)
            .map(|i| {
                json!({"cell_type": "markdown", "metadata": {}, "source": format!("cell number {i} {}", "x".repeat(60))})
            })
            .collect();
        let nb = serde_json::to_string_pretty(
            &json!({"cells": cells, "metadata": {}, "nbformat": 4, "nbformat_minor": 4}),
        )
        .unwrap();
        let first = read(&nb, "big.ipynb", 0, None).unwrap();
        assert!(first.chars().count() <= crate::tools::RESULT_BODY_CHARS);
        let next: u64 = first
            .rsplit("\"offset\": ")
            .next()
            .unwrap()
            .split(' ')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert!(next > 10 && next < 400, "{next}");
        let second = read(&nb, "big.ipynb", next, None).unwrap();
        assert!(second.contains(&format!("[{next}] markdown")), "{second}");
    }

    #[test]
    fn a_replaced_cell_keeps_everything_else_byte_for_byte() {
        let r = edit(
            NB,
            &[CellEdit::Replace {
                cell: 0,
                source: "# New\nbody".into(),
            }],
        )
        .unwrap();
        // The second cell, the metadata and the end of the file are the same text.
        let tail = &NB[NB.find("  {\n   \"cell_type\": \"code\"").unwrap()..];
        assert!(r.text.ends_with(tail), "{}", r.text);
        assert!(r.text.contains("\"# New\\n\",\n    \"body\""), "{}", r.text);
        assert_eq!(cells_of(&r.text).len(), 2);
        assert_eq!(cells_of(&r.text)[0]["id"], "aaaaaaaa");
    }

    #[test]
    fn replacing_a_code_cell_clears_its_outputs_and_count() {
        let r = edit(
            NB,
            &[CellEdit::Replace {
                cell: 1,
                source: "x = 1".into(),
            }],
        )
        .unwrap();
        let c = &cells_of(&r.text)[1];
        assert_eq!(c["outputs"], json!([]));
        assert_eq!(c["execution_count"], Value::Null);
        assert_eq!(c["source"], json!(["x = 1"]));
        // Other fields of the cell are kept, in the same order.
        assert_eq!(c["metadata"], json!({"tags": ["keep"]}));
        assert_eq!(c["id"], "bbbbbbbb");
        let keys: Vec<&String> = c.as_object().unwrap().keys().collect();
        assert_eq!(keys.len(), 6);
        let at = |k: &str| r.text.find(&format!("\"{k}\"")).unwrap();
        assert!(at("cell_type") < at("execution_count"));
        assert!(r.text.find("\"outputs\": []").is_some(), "{}", r.text);
        // The first cell is untouched.
        assert!(r.text.contains("\"# Title\\n\",\n    \"text\""));
    }

    #[test]
    fn insert_delete_move_and_type() {
        let r = edit(
            NB,
            &[CellEdit::Insert {
                at: Some(1),
                kind: CellType::Markdown,
                source: "middle".into(),
            }],
        )
        .unwrap();
        let cs = cells_of(&r.text);
        assert_eq!(cs.len(), 3);
        assert_eq!(cs[1]["cell_type"], "markdown");
        assert_eq!(cs[1]["source"], json!(["middle"]));
        // nbformat 4.5 wants an id, and it is new.
        let id = cs[1]["id"].as_str().unwrap();
        assert_eq!(id.len(), 8);
        assert_ne!(id, "aaaaaaaa");
        assert!(cs[1].get("outputs").is_none());
        assert_eq!((r.cells_before, r.cells_after), (2, 3));

        let r = edit(NB, &[CellEdit::Delete { cell: 0 }]).unwrap();
        assert_eq!(cells_of(&r.text).len(), 1);
        assert_eq!(cells_of(&r.text)[0]["id"], "bbbbbbbb");

        let r = edit(NB, &[CellEdit::Move { cell: 1, to: 0 }]).unwrap();
        assert_eq!(cells_of(&r.text)[0]["id"], "bbbbbbbb");
        // Moved cells keep their text exactly.
        assert!(
            r.text
                .contains("\"outputs\": [\n    {\n     \"name\": \"stdout\"")
        );

        let r = edit(
            NB,
            &[CellEdit::SetType {
                cell: 1,
                kind: CellType::Markdown,
            }],
        )
        .unwrap();
        let c = &cells_of(&r.text)[1];
        assert_eq!(c["cell_type"], "markdown");
        assert!(c.get("outputs").is_none() && c.get("execution_count").is_none());
        let r = edit(
            NB,
            &[CellEdit::SetType {
                cell: 0,
                kind: CellType::Code,
            }],
        )
        .unwrap();
        let c = &cells_of(&r.text)[0];
        assert_eq!(c["outputs"], json!([]));
        assert_eq!(c["execution_count"], Value::Null);
        // The same type changes nothing.
        let r = edit(
            NB,
            &[CellEdit::SetType {
                cell: 0,
                kind: CellType::Markdown,
            }],
        )
        .unwrap();
        assert_eq!(r.text, NB);
    }

    #[test]
    fn edits_apply_in_order_and_refuse_a_bad_cell_number() {
        let r = edit(
            NB,
            &[
                CellEdit::Insert {
                    at: None,
                    kind: CellType::Code,
                    source: "a\nb\n".into(),
                },
                CellEdit::Replace {
                    cell: 2,
                    source: "c".into(),
                },
                CellEdit::Move { cell: 2, to: 0 },
            ],
        )
        .unwrap();
        let cs = cells_of(&r.text);
        assert_eq!(cs[0]["source"], json!(["c"]));
        for bad in [
            CellEdit::Delete { cell: 2 },
            CellEdit::Replace {
                cell: 9,
                source: String::new(),
            },
            CellEdit::Move { cell: 0, to: 2 },
            CellEdit::Insert {
                at: Some(3),
                kind: CellType::Raw,
                source: String::new(),
            },
        ] {
            assert!(edit(NB, &[bad]).is_err());
        }
        // One bad edit changes nothing, because nothing is returned.
        assert!(
            edit(
                NB,
                &[CellEdit::Delete { cell: 0 }, CellEdit::Delete { cell: 5 }]
            )
            .is_err()
        );
    }

    #[test]
    fn the_indent_of_the_file_is_kept() {
        let four = serde_json::to_string_pretty(&json!({"cells": [{"cell_type": "code", "execution_count": null, "metadata": {}, "outputs": [], "source": ["x"]}], "metadata": {}, "nbformat": 4, "nbformat_minor": 4}))
            .unwrap()
            .replace("  ", "    ");
        let r = edit(
            &four,
            &[CellEdit::Insert {
                at: None,
                kind: CellType::Code,
                source: "y\nz".into(),
            }],
        )
        .unwrap();
        assert!(
            r.text
                .contains("        {\n            \"cell_type\": \"code\""),
            "{}",
            r.text
        );
        assert!(r.text.contains("            \"source\": [\n                \"y\\n\",\n                \"z\"\n            ]"), "{}", r.text);
        // Before nbformat 4.5 cells have no id.
        assert!(!cells_of(&r.text)[1].as_object().unwrap().contains_key("id"));
        // A compact notebook stays compact.
        let compact = r#"{"cells":[],"metadata":{},"nbformat":4,"nbformat_minor":4}"#;
        let r = edit(
            compact,
            &[CellEdit::Insert {
                at: None,
                kind: CellType::Markdown,
                source: "hi".into(),
            }],
        )
        .unwrap();
        assert!(!r.text.contains('\n'), "{}", r.text);
        assert_eq!(cells_of(&r.text)[0]["source"], json!(["hi"]));
    }

    #[test]
    fn a_source_written_as_text_stays_text() {
        let nb = r#"{"cells":[{"cell_type":"markdown","metadata":{},"source":"old"}],"metadata":{},"nbformat":4,"nbformat_minor":4}"#;
        let r = edit(
            nb,
            &[CellEdit::Replace {
                cell: 0,
                source: "new".into(),
            }],
        )
        .unwrap();
        assert_eq!(cells_of(&r.text)[0]["source"], json!("new"));
    }

    #[test]
    fn things_that_are_not_notebooks_are_refused() {
        for (text, says) in [
            ("not json", "not a JSON object"),
            ("[1,2]", "not a JSON object"),
            (r#"{"cells":[]}"#, "no `nbformat`"),
            (r#"{"cells":[],"nbformat":3}"#, "nbformat 3"),
            (r#"{"nbformat":4}"#, "no `cells`"),
            (r#"{"cells":5,"nbformat":4}"#, "not a list"),
        ] {
            let e = edit(text, &[CellEdit::Delete { cell: 0 }]).unwrap_err();
            assert!(e.contains(says), "{text}: {e}");
            assert!(read(text, "x", 0, None).is_err());
        }
    }

    #[test]
    fn the_edits_argument_is_checked() {
        let ok = parse_edits(Some(&json!([
            {"op": "replace", "cell": 1, "source": "x"},
            {"op": "insert", "type": "markdown", "source": "t"},
            {"op": "insert", "cell": 0},
            {"op": "delete", "cell": 2},
            {"op": "move", "cell": 0, "to": 3},
            {"op": "type", "cell": 0, "type": "raw"}
        ])))
        .unwrap();
        assert_eq!(ok.len(), 6);
        for bad in [
            json!([]),
            json!("x"),
            json!([{"cell": 1}]),
            json!([{"op": "run", "cell": 1}]),
            json!([{"op": "replace", "cell": 1}]),
            json!([{"op": "replace", "cell": -1, "source": "x"}]),
            json!([{"op": "delete", "cell": 1, "source": "x"}]),
            json!([{"op": "type", "cell": 1, "type": "html"}]),
            json!([{"op": "type", "cell": 1}]),
            json!([{"op": "move", "cell": 1}]),
            json!(vec![json!({"op": "delete", "cell": 0}); EDITS_MAX + 1]),
        ] {
            assert!(parse_edits(Some(&bad)).is_err(), "{bad}");
        }
        assert!(parse_edits(None).is_err());
    }

    /// The list of cells is found without reading what is in them, so what
    /// comes out is read whole once: what cannot be read is not written.
    #[test]
    fn an_edit_of_a_notebook_nested_too_deeply_to_be_read_is_refused() {
        let deep = format!("{}{}", "[".repeat(200), "]".repeat(200));
        let nb = format!(
            r#"{{"cells":[{{"cell_type":"markdown","metadata":{{}},"source":"old"}}],"metadata":{{"d":{deep}}},"nbformat":4,"nbformat_minor":4}}"#
        );
        let why = edit(
            &nb,
            &[CellEdit::Replace {
                cell: 0,
                source: "new".into(),
            }],
        )
        .unwrap_err();
        assert_eq!(
            why,
            "The edited notebook would not be valid JSON. Nothing was changed."
        );
    }
}
