//! `fs.read` of an image or a PDF, and `fs.attach` (section 6). What a file
//! is comes from its first bytes, never from its name. An image is described
//! and handed to the engine as a file to attach; a PDF gives its text, page
//! by page, in parts like any long text. Nothing in a file is run or
//! followed.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

use super::Fail;
use crate::media::{
    self, IMAGE_MAX_BYTES, ImageKind, SNIFF_BYTES, Sniffed, image_info, image_size_only,
};
use crate::node::Inner;
use crate::paths::display;
use crate::pdf::{self, PDF_MAX_BYTES, PdfError, PdfText};
use crate::text::{bytes, io_text, thousands};
use crate::types::OutFile;

/// Most files `fs.attach` may name in one message is the engine's to limit;
/// the node only caps one file.
pub(crate) const ATTACH_MAX_BYTES: u64 = IMAGE_MAX_BYTES;

/// A size in plain words: `34 KB`, `2.1 MB`.
pub(crate) fn size_words(n: u64) -> String {
    if n < 1024 {
        format!("{n} bytes")
    } else if n < 1024 * 1024 {
        format!("{} KB", n.div_ceil(1024))
    } else {
        format!("{:.1} MB", n as f64 / (1024.0 * 1024.0))
    }
}

/// The file name without its extension.
fn stem_of(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "file".into())
}

/// The extension of a file name when it is plain (letters and digits, at
/// most eight).
fn plain_ext(path: &Path) -> Option<String> {
    let e = path.extension()?.to_string_lossy().to_ascii_lowercase();
    (!e.is_empty() && e.len() <= 8 && e.bytes().all(|b| b.is_ascii_alphanumeric())).then_some(e)
}

fn pages_words(pages: usize, capped: bool) -> String {
    let n = thousands(pages as u64);
    match (pages, capped) {
        (1, false) => "1 page".into(),
        (_, false) => format!("{n} pages"),
        (_, true) => format!("at least {n} pages"),
    }
}

/// The first `max` bytes of `f`, which is the file at `path`, and whether the
/// file has more.
fn take_bytes(f: File, max: u64, path: &Path) -> io::Result<(Vec<u8>, bool)> {
    let mut data = Vec::new();
    crate::fault::at("files.read", path).and_then(|()| f.take(max + 1).read_to_end(&mut data))?;
    let more = data.len() as u64 > max;
    data.truncate(usize::try_from(max).unwrap_or(usize::MAX));
    Ok((data, more))
}

/// The text `read` gets from a PDF, or why there is none, in words. A hostile
/// file must never take the node down: a panic of the reader is an error.
fn read_or_say(
    shown: &str,
    read: impl FnOnce() -> Result<PdfText, PdfError> + std::panic::UnwindSafe,
) -> Result<PdfText, Fail> {
    let why = match std::panic::catch_unwind(read) {
        Ok(Ok(r)) => return Ok(r),
        Ok(Err(PdfError::Encrypted)) => {
            "is an encrypted PDF. Galamay does not read encrypted PDFs."
        }
        Ok(Err(PdfError::NoPages)) => {
            "starts like a PDF, but no page could be found in it. It may be damaged. It was not read."
        }
        Ok(Err(PdfError::TooLong)) => "is a PDF that takes too long to read. It was not read.",
        Err(_) => "starts like a PDF, but it could not be read. It may be damaged.",
    };
    Err(Fail::new(format!("{shown} {why}")))
}

/// Said of a PDF of which something was left out.
const PARTIAL: &str = " Text may be missing: a part of the PDF is damaged, too large or packed in a way Galamay cannot read.";

impl Inner {
    /// What `fs.read` finds at the start of a file: an image or a PDF, or
    /// `None` for any other file.
    pub(super) fn sniff_file(&self, f: &mut File) -> io::Result<Option<Sniffed>> {
        let mut head = Vec::with_capacity(SNIFF_BYTES);
        f.by_ref()
            .take(SNIFF_BYTES as u64)
            .read_to_end(&mut head)
            .and_then(|_| io::Seek::seek(f, io::SeekFrom::Start(0)))?;
        Ok(media::sniff(&head).filter(|s| !matches!(s, Sniffed::Zip)))
    }

    /// `fs.read` of an image: its type and size in words, and the image
    /// itself for the engine to attach.
    pub(super) fn op_read_image(
        &self,
        task: &str,
        path: &Path,
        f: File,
        kind: ImageKind,
        offset: u64,
        size: u64,
    ) -> Result<String, Fail> {
        let shown = display(path);
        let fail_io = |e: io::Error| Fail::new(format!("Could not read {shown}: {}.", io_text(&e)));
        if offset > 0 {
            return Err(Fail::new(format!(
                "{shown} is {} image, not text, so it has no byte offsets. Call fs.read with just its path.",
                kind.with_article()
            )));
        }
        if size > IMAGE_MAX_BYTES {
            let (head, _) = take_bytes(f, 64 * 1024, path).map_err(fail_io)?;
            let dims = image_size_only(kind, &head)
                .map(|(w, h)| format!(", {w} x {h} pixels"))
                .unwrap_or_default();
            return Err(Fail::new(format!(
                "{shown} is {} image{dims} of {} ({}). Galamay shows images of at most {}, so it was not read.",
                kind.with_article(),
                size_words(size),
                bytes(size),
                size_words(IMAGE_MAX_BYTES)
            )));
        }
        let (data, more) = take_bytes(f, IMAGE_MAX_BYTES, path).map_err(fail_io)?;
        if more {
            return Err(Fail::new(format!(
                "{shown} grew past {} while it was read, so it was not read.",
                size_words(IMAGE_MAX_BYTES)
            )));
        }
        let info = image_info(kind, &data).map_err(|why| {
            Fail::new(format!(
                "{shown} starts like {} image, but {why}. It was not read or attached.",
                kind.with_article()
            ))
        })?;
        self.taint_for(task, &shown)?;
        let n = data.len() as u64;
        self.cur_files.borrow_mut().push(OutFile {
            stem: stem_of(path),
            ext: None,
            mime: kind.mime().into(),
            bytes: data,
        });
        Ok(format!(
            "{shown} is {} image: {} x {} pixels, {} ({}).",
            kind.with_article(),
            thousands(u64::from(info.width)),
            thousands(u64::from(info.height)),
            size_words(n),
            bytes(n)
        ))
    }

    /// `fs.read` of a PDF: its text from byte `offset` of the text, with the
    /// page numbers in it, at most `max_bytes`.
    pub(super) fn op_read_pdf(
        &self,
        task: &str,
        path: &Path,
        f: File,
        offset: u64,
        max_bytes: u64,
        size: u64,
    ) -> Result<String, Fail> {
        let shown = display(path);
        let fail_io = |e: io::Error| Fail::new(format!("Could not read {shown}: {}.", io_text(&e)));
        if size > PDF_MAX_BYTES {
            return Err(Fail::new(format!(
                "{shown} is a PDF of {} ({}). Galamay reads PDFs of at most {}, so it was not read.",
                size_words(size),
                bytes(size),
                size_words(PDF_MAX_BYTES)
            )));
        }
        let (data, more) = take_bytes(f, PDF_MAX_BYTES, path).map_err(fail_io)?;
        if more {
            return Err(Fail::new(format!(
                "{shown} grew past {} while it was read, so it was not read.",
                size_words(PDF_MAX_BYTES)
            )));
        }
        let need = usize::try_from(offset.saturating_add(max_bytes).saturating_add(1))
            .unwrap_or(usize::MAX);
        let r = read_or_say(&shown, || pdf::extract(&data, need, path))?;
        let head = format!(
            "{shown} is a PDF of {} ({}).",
            pages_words(r.pages, r.pages_capped),
            size_words(size)
        );
        if !r.any_text {
            self.taint_for(task, &shown)?;
            let mut body = format!("{head} ");
            if r.done && !r.partial {
                body.push_str("It has no text that Galamay can read: it is probably a scan, made of pictures of pages. Galamay does not do character recognition, so nothing of it is shown.");
            } else {
                body.push_str("No text was found in the pages read so far.");
            }
            if r.unreadable {
                body.push_str(" Some text is in fonts that have no character map, so Galamay cannot turn it into letters.");
            }
            if r.partial {
                body.push_str(PARTIAL);
            }
            if let Some(why) = r.stopped {
                body.push_str(&format!(" Reading stopped early: {why}."));
            }
            return Ok(body);
        }
        let text = r.text.as_str();
        let total = text.len() as u64;
        if offset > total {
            return Err(Fail::new(format!(
                "Offset {offset} is past the end of the text read from {shown}, which has {} of text. Offsets go from 0 to {total}.",
                bytes(total)
            )));
        }
        let start = usize::try_from(offset).unwrap_or(usize::MAX);
        if !text.is_char_boundary(start) {
            let near = (0..start)
                .rev()
                .find(|i| text.is_char_boundary(*i))
                .unwrap_or(0);
            return Err(Fail::new(format!(
                "Offset {offset} falls inside a character of the text of {shown}. The nearest offset where a character starts is {near}."
            )));
        }
        let mut end = usize::try_from(offset.saturating_add(max_bytes))
            .unwrap_or(usize::MAX)
            .min(text.len());
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        if end == start && start < text.len() {
            return Err(Fail::new(format!(
                "The character at offset {offset} of the text of {shown} takes more bytes than max_bytes ({max_bytes}). Use a larger max_bytes."
            )));
        }
        self.taint_for(task, &shown)?;
        // What a limit stopped is not read by asking again.
        let more_text = end < text.len() || !(r.done || r.stopped.is_some());
        let mut header = format!("{head} This is bytes {offset} to {end} of its text");
        let whole = r.done && !r.partial;
        if whole {
            header.push_str(&format!(" ({} in all)", bytes(total)));
        }
        if more_text {
            header.push_str(&format!(
                ". More remains: call fs.read with \"offset\": {end}."
            ));
        } else if whole {
            header.push_str(", the end of the text.");
        } else {
            header.push('.');
        }
        if r.partial {
            header.push_str(PARTIAL);
        }
        if let Some(why) = r.stopped {
            header.push_str(&format!(" Reading stopped early: {why}."));
        }
        if r.unreadable {
            header.push_str(" Some text is in fonts that have no character map and is left out.");
        }
        Ok(format!("{header}\n{}", &text[start..end]))
    }

    /// `fs.attach`: the file at `path`, for the engine to attach to the next
    /// message.
    pub(super) fn op_attach(&self, task: &str, path: &Path) -> Result<String, Fail> {
        let shown = display(path);
        let fail_io = |e: io::Error| Fail::new(format!("Could not read {shown}: {}.", io_text(&e)));
        let meta = fs::metadata(path).map_err(fail_io)?;
        if meta.is_dir() {
            return Err(Fail::new(format!(
                "{shown} is a folder. fs.attach attaches one file."
            )));
        }
        if !meta.is_file() {
            return Err(Fail::new(format!("{shown} is not a regular file.")));
        }
        if meta.len() == 0 {
            return Err(Fail::new(format!(
                "{shown} is empty, so there is nothing to attach."
            )));
        }
        if meta.len() > ATTACH_MAX_BYTES {
            return Err(Fail::new(format!(
                "{shown} is {} ({}). At most {} can be attached, so it was not attached.",
                size_words(meta.len()),
                bytes(meta.len()),
                size_words(ATTACH_MAX_BYTES)
            )));
        }
        let f = File::open(path).map_err(fail_io)?;
        self.attach_open(task, path, f)
    }

    /// Attaches what the open file `f` at `path` holds. It may hold more than
    /// its size said a moment ago.
    fn attach_open(&self, task: &str, path: &Path, f: File) -> Result<String, Fail> {
        let shown = display(path);
        let fail_io = |e: io::Error| Fail::new(format!("Could not read {shown}: {}.", io_text(&e)));
        let (data, more) = take_bytes(f, ATTACH_MAX_BYTES, path).map_err(fail_io)?;
        if more {
            return Err(Fail::new(format!(
                "{shown} grew past {} while it was read, so it was not attached.",
                size_words(ATTACH_MAX_BYTES)
            )));
        }
        let (mime, ext): (String, Option<String>) = match media::sniff(&data) {
            Some(Sniffed::Image(kind)) => {
                image_info(kind, &data).map_err(|why| {
                    Fail::new(format!(
                        "{shown} starts like {} image, but {why}. It was not attached.",
                        kind.with_article()
                    ))
                })?;
                (kind.mime().into(), None)
            }
            Some(Sniffed::Pdf) => ("application/pdf".into(), None),
            Some(Sniffed::Zip) => ("application/zip".into(), None),
            None => {
                let text = std::str::from_utf8(&data[..data.len().min(8192)])
                    .is_ok_and(|t| !t.contains('\0'))
                    || std::str::from_utf8(&data).is_ok_and(|t| !t.contains('\0'));
                if text {
                    ("text/plain".into(), plain_ext(path))
                } else {
                    ("application/octet-stream".into(), plain_ext(path))
                }
            }
        };
        self.taint_for(task, &shown)?;
        let n = data.len() as u64;
        self.cur_files.borrow_mut().push(OutFile {
            stem: stem_of(path),
            ext,
            mime: mime.clone(),
            bytes: data,
        });
        Ok(format!(
            "{shown} is {mime}, {} ({}).",
            size_words(n),
            bytes(n)
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_pages_are_in_plain_words() {
        assert_eq!(size_words(512), "512 bytes");
        assert_eq!(size_words(34_816), "34 KB");
        assert_eq!(size_words(2 * 1024 * 1024 + 100_000), "2.1 MB");
        assert_eq!(pages_words(1, false), "1 page");
        assert_eq!(pages_words(1200, false), "1,200 pages");
        assert_eq!(pages_words(100_000, true), "at least 100,000 pages");
    }
}

#[cfg(test)]
mod refusal_tests {
    use super::*;
    use std::io::ErrorKind::PermissionDenied;

    fn node() -> (tempfile::TempDir, crate::Node) {
        let d = tempfile::tempdir().unwrap();
        let (node, _) = crate::Node::open(d.path().join("data")).unwrap();
        (d, node)
    }

    /// A file of `len` bytes that starts with `head`.
    fn file(d: &Path, name: &str, head: &[u8], len: u64) -> std::path::PathBuf {
        let p = d.join(name);
        fs::write(&p, head).unwrap();
        let f = File::options().write(true).open(&p).unwrap();
        f.set_len(len.max(head.len() as u64)).unwrap();
        p
    }

    fn open(p: &Path) -> File {
        File::open(p).unwrap()
    }

    fn said<T: std::fmt::Debug>(r: Result<T, Fail>) -> String {
        r.unwrap_err().body
    }

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

    #[test]
    fn a_file_the_system_will_not_give_is_said_and_nothing_is_attached() {
        let (d, node) = node();
        let p = file(d.path(), "a.bin", PNG, 100);
        let big = file(d.path(), "big.png", PNG, IMAGE_MAX_BYTES + 1);
        let inner = node.lock().unwrap();
        let _no = crate::fault::arm("files.read", d.path(), 0, PermissionDenied);
        for why in [
            said(inner.op_read_image("t", &p, open(&p), ImageKind::Png, 0, 100)),
            said(inner.op_read_image(
                "t",
                &big,
                open(&big),
                ImageKind::Png,
                0,
                IMAGE_MAX_BYTES + 1,
            )),
            said(inner.op_read_pdf("t", &p, open(&p), 0, 100, 100)),
            said(inner.op_attach("t", &p)),
        ] {
            assert!(why.starts_with("Could not read "), "{why}");
        }
        assert!(inner.cur_files.borrow().is_empty());
    }

    #[test]
    fn a_file_that_grew_while_it_was_read_is_not_read() {
        let (d, node) = node();
        let image = file(d.path(), "a.png", PNG, IMAGE_MAX_BYTES + 1);
        let pdf = file(d.path(), "a.pdf", b"%PDF-", PDF_MAX_BYTES + 1);
        let inner = node.lock().unwrap();
        // The size each was found to have before it was opened.
        for (why, limit) in [
            (
                said(inner.op_read_image("t", &image, open(&image), ImageKind::Png, 0, 10)),
                IMAGE_MAX_BYTES,
            ),
            (
                said(inner.op_read_pdf("t", &pdf, open(&pdf), 0, 100, 10)),
                PDF_MAX_BYTES,
            ),
            (
                said(inner.attach_open("t", &image, open(&image))),
                ATTACH_MAX_BYTES,
            ),
        ] {
            let grew = format!("grew past {} while it was read", size_words(limit));
            assert!(why.contains(&grew), "{why}");
        }
        assert!(inner.cur_files.borrow().is_empty());
    }

    #[test]
    fn a_reader_that_fails_badly_is_an_error_like_any_other() {
        let why = said(read_or_say("a.pdf", || panic!("a fault of the reader")).map(|r| r.pages));
        assert_eq!(
            why,
            "a.pdf starts like a PDF, but it could not be read. It may be damaged."
        );
    }

    #[test]
    fn names_without_a_stem_or_an_extension() {
        assert_eq!(stem_of(Path::new("..")), "file");
        assert_eq!(stem_of(Path::new("a.txt")), "a");
        assert_eq!(plain_ext(Path::new("a.")), None);
        assert_eq!(plain_ext(Path::new("a.TXT")).as_deref(), Some("txt"));
    }

    #[cfg(unix)]
    #[test]
    fn what_is_neither_a_file_nor_a_folder_is_not_attached() {
        let (d, node) = node();
        let p = d.path().join("s");
        let _socket = std::os::unix::net::UnixListener::bind(&p).unwrap();
        let why = said(node.lock().unwrap().op_attach("t", &p));
        assert!(why.ends_with("is not a regular file."), "{why}");
    }
}
