//! `fs.zip` and `fs.unzip` (section 6, "Archives").

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use super::{Fail, OpResult, exists, parent_of, require_folder, s};
use crate::db::OpRecord;
use crate::durable::{
    place_dir_no_clobber, place_file_no_clobber, remove_temp, remove_tree, sync_dir, temp_in,
};
use crate::find;
use crate::hash::{self, hash_file};
use crate::node::Inner;
use crate::paths::{check_windows_name, display, sensitive_in_names};
use crate::text::{bytes, io_text, thousands};
use crate::types::{Request, StepStatus};

/// Most entries one archive may hold, to make or to extract.
pub(crate) const ARCHIVE_ENTRIES_MAX: usize = 10_000;
/// Most bytes one archive may hold, uncompressed, to make or to extract.
pub(crate) const ARCHIVE_BYTES_MAX: u64 = 1024 * 1024 * 1024;

/// One thing to put into a new archive.
struct Item {
    path: PathBuf,
    name: String,
    is_dir: bool,
    len: u64,
}

/// The name an entry of an archive is extracted to, as names below the new
/// folder, or why it is refused: absolute paths, `..`, names Windows does not
/// allow and names Galamay protects are never written.
fn entry_names(raw: &str) -> Result<Vec<String>, String> {
    let shown = crate::text::quote(raw, 120);
    if raw.starts_with('/') || raw.starts_with('\\') || raw.get(1..2) == Some(":") {
        return Err(format!(
            "The archive holds `{shown}`, an absolute path, so nothing was extracted."
        ));
    }
    let trimmed = raw.trim_end_matches(['/', '\\']);
    let names: Vec<String> = trimmed.split(['/', '\\']).map(str::to_string).collect();
    for n in &names {
        if n.is_empty() || n == "." || n == ".." {
            return Err(format!(
                "The archive holds `{shown}`, a name that could reach outside the new folder, so nothing was extracted."
            ));
        }
        check_windows_name(n).map_err(|why| {
            format!(
                "The archive holds `{shown}`, which cannot be written: {why} Nothing was extracted."
            )
        })?;
    }
    if let Some(why) = sensitive_in_names(&names) {
        return Err(format!(
            "The archive holds `{shown}`, which is protected: {why}. Nothing was extracted."
        ));
    }
    Ok(names)
}

impl Inner {
    /// `fs.zip`: a new archive at `to` holding `sources` (files, and folders
    /// with what is in them; links are skipped, never followed).
    pub(super) fn op_zip(
        &mut self,
        task: &str,
        r: &Request,
        summary: &str,
        sources: &[PathBuf],
        to: &Path,
    ) -> OpResult {
        let shown = display(to);
        if exists(to) {
            return Err(Fail::new(format!(
                "{shown} already exists. fs.zip never replaces anything. Nothing was changed."
            )));
        }
        let parent = parent_of(to)?;
        require_folder(parent)?;
        let (items, skipped) = self.zip_items(sources)?;
        let temp = temp_in(parent);
        let mut rec = OpRecord::WriteNew {
            path: s(to),
            hash: String::new(),
            temp: s(&temp),
            part_of: None,
        };
        let (id, step) = self.begin(task, r, summary, &rec, None)?;
        if let Err(e) = write_zip(&temp, &items) {
            remove_temp(&temp);
            return Err(self.fail_row(
                id,
                step,
                &rec,
                format!("Could not make {shown}: {e}. Nothing was changed."),
            ));
        }
        let hash = match hash_file(&temp) {
            Ok(h) => h,
            Err(e) => {
                remove_temp(&temp);
                return Err(self.fail_row(
                    id,
                    step,
                    &rec,
                    format!(
                        "Could not make {shown}: {}. Nothing was changed.",
                        io_text(&e)
                    ),
                ));
            }
        };
        rec = OpRecord::WriteNew {
            path: s(to),
            hash,
            temp: s(&temp),
            part_of: None,
        };
        if let Err(e) = self.db.update(id, StepStatus::Pending, &rec, None, None) {
            remove_temp(&temp);
            return Err(self.fail_row(
                id,
                step,
                &rec,
                format!("Galamay could not record the archive in its journal ({e}). Nothing was changed."),
            ));
        }
        if let Err(e) = place_file_no_clobber(&temp, to) {
            remove_temp(&temp);
            return Err(self.fail_row(
                id,
                step,
                &rec,
                format!(
                    "Could not make {shown}: {}. Nothing was changed.",
                    io_text(&e)
                ),
            ));
        }
        sync_dir(parent);
        let files = items.iter().filter(|i| !i.is_dir).count() as u64;
        let folders = items.len() as u64 - files;
        let total: u64 = items.iter().map(|i| i.len).sum();
        let size = fs::metadata(to).map(|m| m.len()).unwrap_or(0);
        let mut body = format!(
            "Made {shown} ({}) with {} files and {} folders ({} before compression).",
            bytes(size),
            thousands(files),
            thousands(folders),
            bytes(total)
        );
        if skipped > 0 {
            body.push_str(&format!(
                " {} links or protected entries were left out.",
                thousands(skipped)
            ));
        }
        self.finish_row(id, step, &rec, body)
    }

    /// What `fs.zip` puts in, in order, and how many entries it leaves out.
    fn zip_items(&self, sources: &[PathBuf]) -> Result<(Vec<Item>, u64), Fail> {
        let mut items: Vec<Item> = Vec::new();
        let mut skipped = 0u64;
        let mut total = 0u64;
        let mut add = |items: &mut Vec<Item>, it: Item| -> Result<(), Fail> {
            total += it.len;
            if items.len() >= ARCHIVE_ENTRIES_MAX || total > ARCHIVE_BYTES_MAX {
                return Err(Fail::new(format!(
                    "An archive holds at most {} entries and {}; these sources hold more. Nothing was changed.",
                    thousands(ARCHIVE_ENTRIES_MAX as u64),
                    bytes(ARCHIVE_BYTES_MAX)
                )));
            }
            items.push(it);
            Ok(())
        };
        // As extracting compares them.
        let mut names: HashMap<String, String> = HashMap::new();
        for src in sources {
            let shown = display(src);
            let meta = fs::symlink_metadata(src)
                .map_err(|e| Fail::new(format!("Could not read {shown}: {}.", io_text(&e))))?;
            let base = src
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| Fail::new(format!("{shown} has a name an archive cannot hold.")))?
                .to_string();
            if let Some(other) = names.insert(base.to_lowercase(), shown.clone()) {
                return Err(Fail::new(format!(
                    "{other} and {shown} have the same name (upper and lower case count as one), and an archive cannot hold both. Nothing was changed."
                )));
            }
            if meta.file_type().is_symlink() {
                return Err(Fail::new(format!(
                    "{shown} is a link; fs.zip does not follow links. Nothing was changed."
                )));
            }
            if meta.is_file() {
                add(
                    &mut items,
                    Item {
                        path: src.clone(),
                        name: base,
                        is_dir: false,
                        len: meta.len(),
                    },
                )?;
                continue;
            }
            add(
                &mut items,
                Item {
                    path: src.clone(),
                    name: format!("{base}/"),
                    is_dir: true,
                    len: 0,
                },
            )?;
            let mut found: Vec<(PathBuf, bool)> = Vec::new();
            let w = find::Walk {
                pattern: None,
                // Whatever is in it: an archive must not lack anything unsaid.
                depth: u64::MAX,
                all: true,
            };
            let report = find::walk(src, &self.data_dir, &w, |f| {
                if f.is_link {
                    skipped += 1;
                } else {
                    found.push((f.path.clone(), f.is_dir));
                }
                found.len() <= ARCHIVE_ENTRIES_MAX
            });
            if report.unreadable > 0 {
                return Err(Fail::new(format!(
                    "{} folder{} in {} could not be read, so the archive would lack {}. Nothing was changed.",
                    report.unreadable,
                    if report.unreadable == 1 { "" } else { "s" },
                    display(src),
                    if report.unreadable == 1 {
                        "what it holds"
                    } else {
                        "what they hold"
                    },
                )));
            }
            skipped += report.protected as u64;
            found.sort();
            for (p, is_dir) in found {
                let rel = p
                    .strip_prefix(src)
                    .ok()
                    .and_then(|r| r.to_str())
                    .map(|r| r.replace('\\', "/"))
                    .ok_or_else(|| {
                        Fail::new(format!(
                            "{} has a name an archive cannot hold. Nothing was changed.",
                            display(&p)
                        ))
                    })?;
                let len = if is_dir {
                    0
                } else {
                    fs::symlink_metadata(&p).map(|m| m.len()).unwrap_or(0)
                };
                add(
                    &mut items,
                    Item {
                        path: p,
                        name: if is_dir {
                            format!("{base}/{rel}/")
                        } else {
                            format!("{base}/{rel}")
                        },
                        is_dir,
                        len,
                    },
                )?;
            }
        }
        Ok((items, skipped))
    }

    /// `fs.unzip`: the archive at `zip` extracted into the new folder `to`.
    /// Everything is checked before anything is written, written into a
    /// hidden folder next to `to`, and renamed into place at the end.
    pub(super) fn op_unzip(
        &mut self,
        task: &str,
        r: &Request,
        summary: &str,
        zip: &Path,
        to: &Path,
    ) -> OpResult {
        let (zs, ts) = (display(zip), display(to));
        if exists(to) {
            return Err(Fail::new(format!(
                "{ts} already exists. fs.unzip extracts into a new folder only. Nothing was changed."
            )));
        }
        let parent = parent_of(to)?;
        require_folder(parent)?;
        let file = File::open(zip)
            .map_err(|e| Fail::new(format!("Could not read {zs}: {}.", io_text(&e))))?;
        let mut ar = ZipArchive::new(file)
            .map_err(|e| Fail::new(format!("{zs} is not a zip archive Galamay can read ({e}).")))?;
        if ar.len() > ARCHIVE_ENTRIES_MAX {
            return Err(Fail::new(format!(
                "{zs} holds {} entries; Galamay extracts at most {}. Nothing was changed.",
                thousands(ar.len() as u64),
                thousands(ARCHIVE_ENTRIES_MAX as u64)
            )));
        }
        // Every entry is checked before anything is written.
        let mut plan: Vec<(Vec<String>, bool)> = Vec::new();
        let mut declared = 0u64;
        for i in 0..ar.len() {
            let f = ar.by_index_raw(i).map_err(|e| {
                Fail::new(format!(
                    "{zs} could not be read ({e}). Nothing was changed."
                ))
            })?;
            if f.encrypted() {
                return Err(Fail::new(format!(
                    "{zs} holds encrypted entries, which Galamay does not extract. Nothing was changed."
                )));
            }
            if f.is_symlink() {
                return Err(Fail::new(format!(
                    "{zs} holds a link ({}), which Galamay does not extract. Nothing was changed.",
                    crate::text::quote(f.name(), 120)
                )));
            }
            let names = entry_names(f.name()).map_err(Fail::new)?;
            declared = declared.saturating_add(f.size());
            plan.push((names, f.is_dir()));
        }
        if declared > ARCHIVE_BYTES_MAX {
            return Err(Fail::new(format!(
                "{zs} would extract to {}; Galamay extracts at most {}. Nothing was changed.",
                bytes(declared),
                bytes(ARCHIVE_BYTES_MAX)
            )));
        }
        let temp = temp_in(parent);
        let mut rec = OpRecord::Extract {
            path: s(to),
            temp: s(&temp),
            fingerprint: None,
        };
        let (id, step) = self.begin(task, r, summary, &rec, None)?;
        let fail = |this: &Self, rec: &OpRecord, msg: String| {
            let _ = remove_tree(&temp);
            this.fail_row(id, step, rec, format!("{msg} Nothing was changed."))
        };
        if let Err(e) = fs::create_dir(&temp) {
            return Err(fail(
                self,
                &rec,
                format!("Could not extract {zs}: {}.", io_text(&e)),
            ));
        }
        let (mut files, mut folders, mut written) = (0u64, 0u64, 0u64);
        for (i, (names, is_dir)) in plan.iter().enumerate() {
            let mut dest = temp.clone();
            for n in names {
                dest.push(n);
            }
            if *is_dir {
                if let Err(e) = fs::create_dir_all(&dest) {
                    return Err(fail(
                        self,
                        &rec,
                        format!("Could not extract {zs}: {}.", io_text(&e)),
                    ));
                }
                folders += 1;
                continue;
            }
            let mut entry = match ar.by_index(i) {
                Ok(e) => e,
                Err(e) => return Err(fail(self, &rec, format!("{zs} could not be read ({e})."))),
            };
            let res = dest
                .parent()
                .map_or(Ok(()), fs::create_dir_all)
                .and_then(|()| OpenOptions::new().write(true).create_new(true).open(&dest))
                .and_then(|mut out| {
                    let room = ARCHIVE_BYTES_MAX - written;
                    let n = io::copy(&mut (&mut entry).take(room + 1), &mut out)?;
                    out.sync_all()?;
                    Ok(n)
                });
            match res {
                Ok(n) => {
                    written += n;
                    if written > ARCHIVE_BYTES_MAX {
                        return Err(fail(
                            self,
                            &rec,
                            format!(
                                "{zs} extracts to more than {}, more than its entries declare, so Galamay stopped.",
                                bytes(ARCHIVE_BYTES_MAX)
                            ),
                        ));
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    return Err(fail(
                        self,
                        &rec,
                        format!(
                            "{zs} holds two entries with the name {} (names are compared without letter case).",
                            crate::text::quote(&names.join("/"), 120)
                        ),
                    ));
                }
                Err(e) => {
                    return Err(fail(
                        self,
                        &rec,
                        format!("Could not extract {zs}: {}.", io_text(&e)),
                    ));
                }
            }
            files += 1;
        }
        let print = match hash::fingerprint(&temp, true) {
            Ok(p) => p,
            Err(e) => {
                return Err(fail(
                    self,
                    &rec,
                    format!("Could not extract {zs}: {}.", io_text(&e)),
                ));
            }
        };
        rec = OpRecord::Extract {
            path: s(to),
            temp: s(&temp),
            fingerprint: Some(print),
        };
        if let Err(e) = self.db.update(id, StepStatus::Pending, &rec, None, None) {
            return Err(fail(
                self,
                &rec,
                format!("Galamay could not record the extraction in its journal ({e})."),
            ));
        }
        // A plain rename would replace a file made under this name meanwhile.
        if let Err(e) = place_dir_no_clobber(&temp, to) {
            let msg = if exists(to) {
                format!(
                    "{ts} appeared while Galamay was extracting, so Galamay did not replace it."
                )
            } else {
                format!("Could not extract {zs}: {}.", io_text(&e))
            };
            return Err(fail(self, &rec, msg));
        }
        sync_dir(parent);
        self.finish_row(
            id,
            step,
            &rec,
            format!(
                "Extracted {} files and {} folders ({}) from {zs} into the new folder {ts}.",
                thousands(files),
                thousands(folders),
                bytes(written)
            ),
        )
    }
}

/// Writes the archive of `items` to the new file `path`.
fn write_zip(path: &Path, items: &[Item]) -> Result<(), String> {
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| io_text(&e))?;
    let mut z = ZipWriter::new(file);
    let opts = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .large_file(true);
    let mut buf = vec![0u8; 256 * 1024];
    for it in items {
        if it.is_dir {
            z.add_directory(it.name.as_str(), opts)
                .map_err(|e| e.to_string())?;
            continue;
        }
        let mut src = File::open(&it.path)
            .map_err(|e| format!("{} could not be read ({})", display(&it.path), io_text(&e)))?;
        z.start_file(it.name.as_str(), opts)
            .map_err(|e| e.to_string())?;
        loop {
            let k = src.read(&mut buf).map_err(|e| io_text(&e))?;
            if k == 0 {
                break;
            }
            z.write_all(&buf[..k]).map_err(|e| io_text(&e))?;
        }
    }
    let file = z.finish().map_err(|e| e.to_string())?;
    file.sync_all().map_err(|e| io_text(&e))?;
    Ok(())
}
