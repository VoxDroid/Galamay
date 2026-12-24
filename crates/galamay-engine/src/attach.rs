//! Files the engine sends with a results message (section 3,
//! "Attachments"), and the user's two attachment settings.
//!
//! Files are held in memory, at most [`MAX_HELD_BYTES`] in all; the oldest
//! go first. The extension fetches each in parts with `get_attachment`
//! while it sends the message, so a file is needed only for a short time.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use galamay_protocol::wire::{ATTACHMENT_PART_BYTES, Attachment, MAX_ATTACHMENT_BYTES};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Most bytes held for all tasks together.
pub(crate) const MAX_HELD_BYTES: usize = 64 * 1024 * 1024;
// One file alone is never more than all that is held, so the file just
// added is never the one that goes.
const _: () = assert!(MAX_ATTACHMENT_BYTES <= MAX_HELD_BYTES as u64);
/// The settings file in the data folder.
pub const ATTACHMENT_SETTINGS_FILE: &str = "attachment-settings.json";

/// The user's attachment settings (section 3, "Attachments").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentSettings {
    /// "Send long results as an attached text file". Off by default. When
    /// off, a long result stays bounded text that the AI reads in pages.
    #[serde(default)]
    pub long_results_as_file: bool,
    /// "Let the AI attach files to the chat". On by default: each file is
    /// attached only because the AI asked and the user approved the call.
    #[serde(default = "yes")]
    pub ai_attachments: bool,
}

fn yes() -> bool {
    true
}

impl Default for AttachmentSettings {
    fn default() -> Self {
        Self {
            long_results_as_file: false,
            ai_attachments: true,
        }
    }
}

impl AttachmentSettings {
    /// Reads the settings, or the defaults.
    pub(crate) fn load(dir: &Path) -> AttachmentSettings {
        std::fs::read(dir.join(ATTACHMENT_SETTINGS_FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// Writes the settings: a temporary file, then a rename.
    pub(crate) fn save(&self, dir: &Path) -> Result<(), String> {
        let tmp = dir.join(format!("{ATTACHMENT_SETTINGS_FILE}.tmp"));
        serde_json::to_vec_pretty(self)
            .map_err(std::io::Error::from)
            .and_then(|bytes| std::fs::write(&tmp, bytes))
            .and_then(|()| std::fs::rename(&tmp, dir.join(ATTACHMENT_SETTINGS_FILE)))
            .map_err(|e| format!("the attachment settings could not be saved ({e})"))
    }
}

/// A file to attach, before it is stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NewFile {
    /// A name without extension, such as `github-screenshot`.
    pub stem: String,
    /// Its media type.
    pub mime: String,
    /// The extension to give it (plain letters and digits, no dot), when the
    /// media type's own is not wanted: a text file keeps `rs` or `md`.
    pub ext: Option<String>,
    /// Its bytes.
    pub bytes: Vec<u8>,
}

struct Held {
    task: String,
    call_id: String,
    info: Attachment,
    bytes: Arc<Vec<u8>>,
}

#[derive(Default)]
struct Inner {
    held: VecDeque<Held>,
    total: usize,
    next: u64,
}

/// The files waiting to be fetched.
#[derive(Clone, Default)]
pub(crate) struct AttachStore {
    inner: Arc<Mutex<Inner>>,
}

/// The file extension for a media type.
fn extension(mime: &str) -> &'static str {
    match mime.split(';').next().unwrap_or("").trim() {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/svg+xml" => "svg",
        "image/bmp" => "bmp",
        "application/zip" => "zip",
        "audio/wav" | "audio/x-wav" => "wav",
        "audio/mpeg" => "mp3",
        "audio/ogg" => "ogg",
        "application/pdf" => "pdf",
        "application/json" => "json",
        "text/plain" => "txt",
        "text/markdown" => "md",
        "text/csv" => "csv",
        _ => "bin",
    }
}

/// A media type made safe to pass on: `type/subtype` of plain characters,
/// or `application/octet-stream`.
fn clean_mime(mime: &str) -> String {
    let m = mime
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let ok = m.len() <= 100
        && m.split('/').count() == 2
        && m.split('/').all(|p| !p.is_empty())
        && m.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'.' | b'+' | b'-' | b'_'));
    if ok {
        m
    } else {
        "application/octet-stream".into()
    }
}

/// `n` bytes in plain words: 512 bytes, 34 KB, 2.1 MB.
pub(crate) fn size_words(n: u64) -> String {
    if n < 1024 {
        format!("{n} bytes")
    } else if n < 1024 * 1024 {
        format!("{} KB", n.div_ceil(1024))
    } else {
        format!("{:.1} MB", n as f64 / (1024.0 * 1024.0))
    }
}

impl AttachStore {
    /// Holds `file` for call `call_id` of `task`, and returns how the
    /// `send_text` names it.
    pub(crate) fn add(
        &self,
        task: &str,
        call_id: &str,
        file: NewFile,
    ) -> Result<Attachment, String> {
        if file.bytes.len() as u64 > MAX_ATTACHMENT_BYTES {
            return Err(format!(
                "it is {}, more than the {} an attachment may be",
                size_words(file.bytes.len() as u64),
                size_words(MAX_ATTACHMENT_BYTES)
            ));
        }
        let mime = clean_mime(&file.mime);
        let stem: String = file
            .stem
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '-'
                }
            })
            .take(80)
            .collect();
        let mut g = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        g.next += 1;
        let id = format!("a{}", g.next);
        let ext = file
            .ext
            .as_deref()
            .filter(|e| {
                !e.is_empty() && e.len() <= 8 && e.bytes().all(|b| b.is_ascii_alphanumeric())
            })
            .map_or_else(|| extension(&mime).to_owned(), str::to_ascii_lowercase);
        let name = format!("{stem}-{}.{ext}", g.next);
        let info = Attachment {
            id,
            name,
            mime,
            bytes: file.bytes.len() as u64,
            sha256: Sha256::digest(&file.bytes)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect(),
        };
        g.total += file.bytes.len();
        g.held.push_back(Held {
            task: task.to_owned(),
            call_id: call_id.to_owned(),
            info: info.clone(),
            bytes: Arc::new(file.bytes),
        });
        while g.total > MAX_HELD_BYTES {
            let total = g.total;
            g.total = g.held.pop_front().map_or(0, |old| total - old.bytes.len());
        }
        Ok(info)
    }

    /// The files of these calls of `task`, in the order they were added, at
    /// most [`galamay_protocol::wire::MAX_ATTACHMENTS`].
    pub(crate) fn for_calls(&self, task: &str, call_ids: &[&str]) -> Vec<Attachment> {
        let g = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        g.held
            .iter()
            .filter(|h| h.task == task && call_ids.contains(&h.call_id.as_str()))
            .map(|h| h.info.clone())
            .take(galamay_protocol::wire::MAX_ATTACHMENTS)
            .collect()
    }

    /// How many files the calls `call_ids` of `task` have attached so far.
    pub(crate) fn count_for(&self, task: &str, call_ids: &[&str]) -> usize {
        let g = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        g.held
            .iter()
            .filter(|h| h.task == task && call_ids.contains(&h.call_id.as_str()))
            .count()
    }

    /// One part of a file: base64 of the bytes from `offset`, and whether
    /// they are the last. `None` when the file is not held or `offset` is
    /// not the start of a part.
    pub(crate) fn part(&self, task: &str, id: &str, offset: u64) -> Option<(String, bool)> {
        let bytes = {
            let g = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            g.held
                .iter()
                .find(|h| h.task == task && h.info.id == id)
                .map(|h| h.bytes.clone())?
        };
        // An offset past what a `usize` holds is past every file.
        let start = usize::try_from(offset).unwrap_or(usize::MAX);
        if start % ATTACHMENT_PART_BYTES != 0 || (start >= bytes.len() && start != 0) {
            return None;
        }
        let end = (start + ATTACHMENT_PART_BYTES).min(bytes.len());
        let data = base64::engine::general_purpose::STANDARD.encode(&bytes[start..end]);
        Some((data, end == bytes.len()))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn files_are_named_hashed_and_served_in_parts() {
        let s = AttachStore::default();
        let bytes: Vec<u8> = (0..(ATTACHMENT_PART_BYTES + 10)).map(|i| i as u8).collect();
        let a = s
            .add(
                "t1",
                "c1",
                NewFile {
                    stem: "files shot".into(),
                    mime: "image/PNG".into(),
                    ext: None,
                    bytes: bytes.clone(),
                },
            )
            .unwrap();
        assert!(a.check().is_ok());
        assert_eq!(a.name, "files-shot-1.png");
        assert_eq!(a.mime, "image/png");
        assert_eq!(s.for_calls("t1", &["c1"]), vec![a.clone()]);
        assert!(s.for_calls("t2", &["c1"]).is_empty());
        let (first, last) = s.part("t1", &a.id, 0).unwrap();
        assert!(!last);
        let (second, last) = s.part("t1", &a.id, ATTACHMENT_PART_BYTES as u64).unwrap();
        assert!(last);
        let b64 = base64::engine::general_purpose::STANDARD;
        let mut back = b64.decode(first).unwrap();
        back.extend(b64.decode(second).unwrap());
        assert_eq!(back, bytes);
        assert!(s.part("t1", &a.id, 5).is_none());
        assert!(s.part("t2", &a.id, 0).is_none());
        assert_eq!(clean_mime("bad mime"), "application/octet-stream");
    }

    #[test]
    fn a_kept_extension_names_the_file_and_calls_are_counted() {
        let s = AttachStore::default();
        let add = |ext: Option<&str>| {
            s.add(
                "t1",
                "c1",
                NewFile {
                    stem: "main".into(),
                    mime: "text/plain".into(),
                    ext: ext.map(Into::into),
                    bytes: b"fn main() {}".to_vec(),
                },
            )
            .unwrap()
        };
        assert_eq!(add(Some("RS")).name, "main-1.rs");
        assert_eq!(add(Some("../x")).name, "main-2.txt");
        assert_eq!(add(None).name, "main-3.txt");
        assert_eq!(s.count_for("t1", &["c1"]), 3);
        assert_eq!(s.count_for("t1", &["c2"]), 0);
        assert_eq!(s.count_for("t2", &["c1"]), 0);
    }

    #[test]
    fn settings_default_to_off_and_on() {
        let s: AttachmentSettings = serde_json::from_str("{}").unwrap();
        assert!(!s.long_results_as_file);
        assert!(s.ai_attachments);
    }

    fn file(stem: &str, mime: &str, ext: Option<&str>, size: usize) -> NewFile {
        NewFile {
            stem: stem.into(),
            mime: mime.into(),
            ext: ext.map(str::to_owned),
            bytes: vec![1; size],
        }
    }

    #[test]
    fn a_name_or_type_from_outside_cannot_leave_its_form() {
        let s = AttachStore::default();
        for (mime, ext) in [
            ("image/png", "png"),
            ("image/jpeg; q=1", "jpg"),
            ("image/gif", "gif"),
            ("image/webp", "webp"),
            ("image/svg+xml", "svg"),
            ("image/bmp", "bmp"),
            ("application/zip", "zip"),
            ("audio/wav", "wav"),
            ("audio/x-wav", "wav"),
            ("audio/mpeg", "mp3"),
            ("audio/ogg", "ogg"),
            ("application/pdf", "pdf"),
            ("application/json", "json"),
            ("text/plain", "txt"),
            ("text/markdown", "md"),
            ("text/csv", "csv"),
            ("video/mp4", "bin"),
        ] {
            let a = s.add("t", "c", file("f", mime, None, 1)).unwrap();
            assert!(a.name.ends_with(&format!(".{ext}")), "{mime}: {}", a.name);
        }
        for bad in [
            "",
            "text",
            "a/b/c",
            "/x",
            "te xt/plain",
            "text/plain\r\nX: y",
        ] {
            let a = s.add("t", "c", file("f", bad, None, 1)).unwrap();
            assert_eq!(a.mime, "application/octet-stream", "{bad:?}");
        }
        let a = s
            .add("t", "c", file("../..\\a b", "x/y", Some("EXE!"), 1))
            .unwrap();
        assert!(a.name.starts_with("------a-b-"), "{}", a.name);
        assert!(a.name.ends_with(".bin") && a.check().is_ok(), "{}", a.name);
        let a = s
            .add("t", "c", file(&"n".repeat(200), "x/y", Some("Tar"), 1))
            .unwrap();
        assert!(a.name.len() < 100 && a.name.ends_with(".tar"), "{}", a.name);
    }

    #[test]
    fn what_is_too_large_is_refused_and_the_oldest_goes_when_too_much_is_held() {
        let s = AttachStore::default();
        let most = usize::try_from(MAX_ATTACHMENT_BYTES).unwrap();
        let e = s
            .add("t", "c", file("big", "x/y", None, most + 1))
            .unwrap_err();
        assert!(e.contains("an attachment may be"), "{e}");
        let first = s.add("t", "c0", file("a", "x/y", None, most)).unwrap();
        for n in 1..=MAX_HELD_BYTES / most {
            s.add("t", &format!("c{n}"), file("a", "x/y", None, most))
                .unwrap();
        }
        assert!(s.part("t", &first.id, 0).is_none());
        assert!(s.for_calls("t", &["c0"]).is_empty());
        // A part starts where a part starts, inside the file.
        let small = s.add("t", "z", file("a", "x/y", None, 3)).unwrap();
        assert!(s.part("t", &small.id, 1).is_none());
        assert!(
            s.part("t", &small.id, ATTACHMENT_PART_BYTES as u64)
                .is_none()
        );
        assert!(s.part("t2", &small.id, 0).is_none());
        let empty = s.add("t", "e", file("a", "x/y", None, 0)).unwrap();
        assert_eq!(s.part("t", &empty.id, 0), Some((String::new(), true)));
    }

    #[test]
    fn sizes_are_said_in_words() {
        for (n, said) in [
            (512, "512 bytes"),
            (1024, "1 KB"),
            (34 * 1024, "34 KB"),
            (2 * 1024 * 1024 + 100 * 1024, "2.1 MB"),
        ] {
            assert_eq!(size_words(n), said);
        }
    }
}

#[cfg(test)]
mod rest_tests;
