//! `fs.read` with `paths`, `tail` or `hex`, `fs.count` and `fs.hash`
//! (section 6).

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use sha2::{Digest, Sha256, Sha512};

use super::{Fail, READ_LINES_FILE_MAX};
use crate::find;
use crate::node::Inner;
use crate::paths::display;
use crate::text::{bytes, io_text, thousands};

/// How many file types `fs.count` names.
const TYPES_SHOWN: usize = 8;
/// Most bytes of a text file whose lines and words `fs.count` counts.
const COUNT_TEXT_MAX: u64 = 64 * 1024 * 1024;

impl Inner {
    /// `fs.read` with `paths`: the start of each file, sharing `max_bytes`.
    /// A file that cannot be read says why in its place.
    pub(super) fn op_read_many(
        &self,
        task: &str,
        paths: &[std::path::PathBuf],
        max_bytes: u64,
    ) -> String {
        let each = (max_bytes / paths.len().max(1) as u64).max(1);
        let parts: Vec<String> = paths
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let body = match self.op_read(task, p, 0, each) {
                    Ok(b) => b,
                    Err(f) => f.body,
                };
                format!("--- file {} of {}\n{body}", i + 1, paths.len())
            })
            .collect();
        parts.join("\n\n")
    }

    /// `fs.read` with `tail`: the last `lines` lines, numbered.
    pub(super) fn op_read_tail(&self, task: &str, path: &Path, lines: u64) -> Result<String, Fail> {
        let shown = display(path);
        let fail_io = |e: io::Error| Fail::new(format!("Could not read {shown}: {}.", io_text(&e)));
        let meta = fs::metadata(path).map_err(fail_io)?;
        if !meta.is_file() || meta.len() > READ_LINES_FILE_MAX {
            // The line reader says why.
            return self.op_read_lines(task, path, 1, lines);
        }
        let mut data = Vec::new();
        File::open(path)
            .and_then(|f| f.take(READ_LINES_FILE_MAX + 1).read_to_end(&mut data))
            .map_err(fail_io)?;
        let total =
            data.split(|b| *b == b'\n').count() as u64 - u64::from(data.last() == Some(&b'\n'));
        let first = total.saturating_sub(lines).saturating_add(1).max(1);
        self.op_read_lines(task, path, first, lines)
    }

    /// `notebook.read`: the cells of a notebook, or one in full.
    pub(super) fn op_notebook_read(
        &self,
        task: &str,
        path: &Path,
        offset: u64,
        cell: Option<u64>,
    ) -> Result<String, Fail> {
        let shown = display(path);
        let fail_io = |e: io::Error| Fail::new(format!("Could not read {shown}: {}.", io_text(&e)));
        let max = crate::tools::WRITE_MAX as u64;
        let meta = fs::metadata(path).map_err(fail_io)?;
        if !meta.is_file() {
            return Err(Fail::new(format!("{shown} is not a file.")));
        }
        if meta.len() > max {
            return Err(Fail::new(format!(
                "{shown} is larger than {} bytes, the most Galamay reads as a notebook.",
                thousands(max)
            )));
        }
        let mut data = Vec::new();
        File::open(path)
            .and_then(|f| f.take(max + 1).read_to_end(&mut data))
            .map_err(fail_io)?;
        let text = String::from_utf8(data).map_err(|_| {
            Fail::new(format!(
                "{shown} is not a UTF-8 text file, so it is not a notebook."
            ))
        })?;
        let out = crate::notebook::read(&text, &shown, offset, cell).map_err(Fail::new)?;
        self.taint_for(task, &shown)?;
        Ok(out)
    }

    /// `fs.read` with `hex`: bytes from `offset` as hex and text, 16 to a
    /// line.
    pub(super) fn op_read_hex(
        &self,
        task: &str,
        path: &Path,
        offset: u64,
        max_bytes: u64,
    ) -> Result<String, Fail> {
        let shown = display(path);
        let fail_io = |e: io::Error| Fail::new(format!("Could not read {shown}: {}.", io_text(&e)));
        let meta = fs::metadata(path).map_err(fail_io)?;
        if !meta.is_file() {
            return Err(Fail::new(format!("{shown} is not a regular file.")));
        }
        let size = meta.len();
        if offset > size {
            return Err(Fail::new(format!(
                "Offset {offset} is past the end of {shown}, which has {size} bytes."
            )));
        }
        let mut f = File::open(path).map_err(fail_io)?;
        let mut buf = Vec::new();
        f.seek(SeekFrom::Start(offset))
            .and_then(|_| f.take(max_bytes).read_to_end(&mut buf))
            .map_err(fail_io)?;
        if !buf.is_empty() {
            self.taint_for(task, &shown)?;
        }
        let end = offset + buf.len() as u64;
        let mut out = if end < size {
            format!(
                "{shown} has {size} bytes. This is bytes {offset} to {end} as hex. More remains: call fs.read with \"hex\": true, \"offset\": {end}."
            )
        } else {
            format!(
                "{shown} has {size} bytes. This is bytes {offset} to {end} as hex, the end of the file."
            )
        };
        for (i, chunk) in buf.chunks(16).enumerate() {
            let at = offset + (i * 16) as u64;
            let hex: Vec<String> = chunk.iter().map(|b| format!("{b:02x}")).collect();
            let text: String = chunk
                .iter()
                .map(|&b| {
                    if b.is_ascii_graphic() || b == b' ' {
                        char::from(b)
                    } else {
                        '.'
                    }
                })
                .collect();
            out.push_str(&format!("\n{at:08x}  {:<47}  |{text}|", hex.join(" ")));
        }
        Ok(out)
    }

    /// `fs.count`: counts below a folder, or the lines, words and
    /// characters of a text file. Shows no content, so it does not taint.
    pub(super) fn op_count(&self, path: &Path, w: &find::Walk<'_>) -> Result<String, Fail> {
        let shown = display(path);
        let meta = fs::metadata(path)
            .map_err(|e| Fail::new(format!("Could not look at {shown}: {}.", io_text(&e))))?;
        if meta.is_file() {
            let mut out = format!("{shown}: {}.", bytes(meta.len()));
            if meta.len() <= COUNT_TEXT_MAX {
                if let Ok(text) = fs::read(path).map(String::from_utf8) {
                    match text {
                        Ok(t) => {
                            let lines = t.lines().count();
                            let words = t.split_whitespace().count();
                            let chars = t.chars().count();
                            out.push_str(&format!(
                                " {} lines, {} words, {} characters.",
                                thousands(lines as u64),
                                thousands(words as u64),
                                thousands(chars as u64)
                            ));
                        }
                        Err(_) => out
                            .push_str(" It is not UTF-8 text, so lines and words are not counted."),
                    }
                }
            }
            return Ok(out);
        }
        if !meta.is_dir() {
            return Err(Fail::new(format!("{shown} is not a file or folder.")));
        }
        let (mut files, mut folders, mut links, mut total) = (0u64, 0u64, 0u64, 0u64);
        let mut types: HashMap<String, (u64, u64)> = HashMap::new();
        let report = find::walk(path, &self.data_dir, w, |f| {
            if f.is_link {
                links += 1;
            } else if f.is_dir {
                folders += 1;
            } else if f.matches {
                files += 1;
                let len = fs::symlink_metadata(&f.path).map(|m| m.len()).unwrap_or(0);
                total += len;
                let ext = f
                    .path
                    .extension()
                    .map(|e| format!(".{}", e.to_string_lossy().to_lowercase()))
                    .unwrap_or_else(|| "(no extension)".into());
                let e = types.entry(ext).or_insert((0, 0));
                e.0 += 1;
                e.1 += len;
            }
            true
        });
        let what = match w.pattern {
            Some(p) => format!(" named \"{}\"", crate::text::quote(p, 64)),
            None => String::new(),
        };
        let mut out = format!(
            "{shown}, at most {} levels down: {} files{what} ({}), {} folders{}.",
            w.depth,
            thousands(files),
            bytes(total),
            thousands(folders),
            if links > 0 {
                format!(", {} links (not followed)", thousands(links))
            } else {
                String::new()
            }
        );
        let mut by: Vec<(String, (u64, u64))> = types.into_iter().collect();
        by.sort_by(|a, b| b.1.0.cmp(&a.1.0).then_with(|| a.0.cmp(&b.0)));
        if !by.is_empty() {
            let shown_types: Vec<String> = by
                .iter()
                .take(TYPES_SHOWN)
                .map(|(e, (n, b))| {
                    format!(
                        "{} {} ({})",
                        thousands(*n),
                        crate::text::quote(e, 40),
                        bytes(*b)
                    )
                })
                .collect();
            out.push_str(&format!("\nMost common types: {}.", shown_types.join(", ")));
        }
        for n in report.notes() {
            out.push('\n');
            out.push_str(&n);
        }
        Ok(out)
    }

    /// `notes.read`: the notes kept for the granted folder `scope`.
    pub(super) fn op_notes_read(
        &self,
        task: &str,
        file: &Path,
        scope: &Path,
    ) -> Result<String, Fail> {
        let shown = display(scope);
        let text = match fs::read(file) {
            Ok(b) => String::from_utf8_lossy(&b).into_owned(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
            Err(e) => {
                return Err(Fail::new(format!(
                    "Could not read the notes for {shown}: {}.",
                    io_text(&e)
                )));
            }
        };
        if text.trim().is_empty() {
            return Ok(format!(
                "No notes are kept for {shown} yet. notes.write adds them, with the user's approval."
            ));
        }
        self.taint_for(task, &format!("the notes for {shown}"))?;
        let text: String = text.chars().take(crate::tools::NOTES_MAX).collect();
        Ok(format!("The notes kept for {shown}:\n{text}"))
    }

    /// `fs.hash`: the SHA-256 or SHA-512 of a file, in hex.
    pub(super) fn op_hash(&self, path: &Path, sha512: bool) -> Result<String, Fail> {
        let shown = display(path);
        let fail_io = |e: io::Error| Fail::new(format!("Could not read {shown}: {}.", io_text(&e)));
        let meta = fs::metadata(path).map_err(fail_io)?;
        if !meta.is_file() {
            return Err(Fail::new(format!(
                "{shown} is not a file; fs.hash checksums one file."
            )));
        }
        let mut f = File::open(path).map_err(fail_io)?;
        let mut buf = vec![0u8; 256 * 1024];
        let mut a = Sha256::new();
        let mut b = Sha512::new();
        let mut n = 0u64;
        loop {
            let k = f.read(&mut buf).map_err(fail_io)?;
            if k == 0 {
                break;
            }
            n += k as u64;
            if sha512 {
                b.update(&buf[..k]);
            } else {
                a.update(&buf[..k]);
            }
        }
        let (name, hex) = if sha512 {
            ("SHA-512", crate::hash::hex(&b.finalize()))
        } else {
            ("SHA-256", crate::hash::hex(&a.finalize()))
        };
        Ok(format!("{name} of {shown} ({}): {hex}", bytes(n)))
    }
}
