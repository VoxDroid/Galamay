//! What a file is, told by its first bytes and never by its name: an image
//! (PNG, JPEG, GIF, WebP, BMP) or a PDF. For an image, the size in pixels
//! and whether the file is whole are read from the headers by hand: nothing
//! is decoded, so a file cannot make Galamay allocate what its pixels would
//! take (a decompression bomb is refused from its header alone).

use std::path::Path;

/// Largest image `fs.read` and `fs.attach` take, in bytes: the most one
/// attachment may be (protocol section 3, "Attachments").
pub(crate) const IMAGE_MAX_BYTES: u64 = galamay_protocol::wire::MAX_ATTACHMENT_BYTES;
/// Longest side of an image, in pixels.
pub(crate) const IMAGE_MAX_SIDE: u32 = 30_000;
/// Most pixels of an image (100 megapixels).
pub(crate) const IMAGE_MAX_PIXELS: u64 = 100_000_000;
/// How many bytes at the start of a file tell its type.
pub(crate) const SNIFF_BYTES: usize = 16;

/// The image formats Galamay knows. SVG is text and is not one of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ImageKind {
    Png,
    Jpeg,
    Gif,
    Webp,
    Bmp,
}

impl ImageKind {
    /// The name with its article. Written out in full: the windows know these
    /// words again to show them in the user's language.
    pub(crate) fn with_article(self) -> &'static str {
        match self {
            Self::Png => "a PNG",
            Self::Jpeg => "a JPEG",
            Self::Gif => "a GIF",
            Self::Webp => "a WebP",
            Self::Bmp => "a BMP",
        }
    }

    /// The media type.
    pub(crate) fn mime(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Gif => "image/gif",
            Self::Webp => "image/webp",
            Self::Bmp => "image/bmp",
        }
    }
}

/// What the first bytes of a file say it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sniffed {
    Image(ImageKind),
    Pdf,
    Zip,
}

/// The type of a file from its first bytes (at most [`SNIFF_BYTES`] are
/// looked at), or `None` for anything else, text included.
pub(crate) fn sniff(head: &[u8]) -> Option<Sniffed> {
    if head.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some(Sniffed::Image(ImageKind::Png))
    } else if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(Sniffed::Image(ImageKind::Jpeg))
    } else if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        Some(Sniffed::Image(ImageKind::Gif))
    } else if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        Some(Sniffed::Image(ImageKind::Webp))
    } else if head.starts_with(b"BM") && head.len() >= 14 {
        Some(Sniffed::Image(ImageKind::Bmp))
    } else if head.starts_with(b"%PDF-") && head.get(5).is_some_and(u8::is_ascii_digit) {
        Some(Sniffed::Pdf)
    } else if head.starts_with(b"PK\x03\x04") {
        Some(Sniffed::Zip)
    } else {
        None
    }
}

/// Reads the first bytes of the file at `path`.
pub(crate) fn head_of(path: &Path) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut buf = Vec::with_capacity(SNIFF_BYTES);
    std::fs::File::open(path)?
        .take(SNIFF_BYTES as u64)
        .read_to_end(&mut buf)?;
    Ok(buf)
}

/// What the headers of an image say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ImageInfo {
    pub kind: ImageKind,
    pub width: u32,
    pub height: u32,
}

fn be32(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

fn be16(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from(u16::from_be_bytes(
        d.get(at..at + 2)?.try_into().ok()?,
    )))
}

fn le32(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

fn le16(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from(u16::from_le_bytes(
        d.get(at..at + 2)?.try_into().ok()?,
    )))
}

fn le24(d: &[u8], at: usize) -> Option<u32> {
    let b = d.get(at..at + 3)?;
    Some(u32::from(b[0]) | u32::from(b[1]) << 8 | u32::from(b[2]) << 16)
}

/// The size and wholeness of an image whose type is `kind`. `data` is the
/// whole file. An error names, in plain words, what is wrong: the headers
/// cannot be read, the file ends too early, or the size is beyond the
/// limits.
pub(crate) fn image_info(kind: ImageKind, data: &[u8]) -> Result<ImageInfo, String> {
    let (width, height) = match kind {
        ImageKind::Png => png(data)?,
        ImageKind::Jpeg => jpeg(data)?,
        ImageKind::Gif => gif(data)?,
        ImageKind::Webp => webp(data)?,
        ImageKind::Bmp => bmp(data)?,
    };
    size_ok(width, height)?;
    Ok(ImageInfo {
        kind,
        width,
        height,
    })
}

/// The size of an image from the start of its file only: the headers that
/// lie in `head`. For a file too large to read whole, so it can still be
/// described.
pub(crate) fn image_size_only(kind: ImageKind, head: &[u8]) -> Option<(u32, u32)> {
    match kind {
        ImageKind::Png => be32(head, 16).zip(be32(head, 20)),
        ImageKind::Gif => le16(head, 6).zip(le16(head, 8)),
        ImageKind::Jpeg => jpeg_size(head).ok(),
        ImageKind::Webp => webp_size(head),
        ImageKind::Bmp => bmp_size(head),
    }
}

fn size_ok(width: u32, height: u32) -> Result<(), String> {
    if width == 0 || height == 0 {
        return Err("it says it is 0 pixels wide or high, so it is damaged".into());
    }
    if width > IMAGE_MAX_SIDE
        || height > IMAGE_MAX_SIDE
        || u64::from(width) * u64::from(height) > IMAGE_MAX_PIXELS
    {
        return Err(format!(
            "it is {width} x {height} pixels, more than the limit of {IMAGE_MAX_SIDE} on a side and {} megapixels, so it is not read",
            IMAGE_MAX_PIXELS / 1_000_000
        ));
    }
    Ok(())
}

const DAMAGED: &str = "its headers cannot be read, so it is damaged";
const CUT: &str = "the file ends too early (it is cut off or only partly saved)";

fn png(d: &[u8]) -> Result<(u32, u32), String> {
    if d.get(12..16) != Some(b"IHDR") || be32(d, 8) != Some(13) {
        return Err(DAMAGED.into());
    }
    let w = be32(d, 16).ok_or(DAMAGED)?;
    let h = be32(d, 20).ok_or(DAMAGED)?;
    // Walk the chunks: each must lie inside the file, and the last must be IEND.
    let mut at = 8usize;
    loop {
        let len = be32(d, at).ok_or(CUT)? as usize;
        let name = d.get(at + 4..at + 8).ok_or(CUT)?;
        let next = at
            .checked_add(12)
            .and_then(|n| n.checked_add(len))
            .ok_or(DAMAGED)?;
        if next > d.len() {
            return Err(CUT.into());
        }
        if name == b"IEND" {
            return Ok((w, h));
        }
        at = next;
    }
}

/// The size from the first start-of-frame marker of a JPEG.
fn jpeg_size(d: &[u8]) -> Result<(u32, u32), String> {
    let mut at = 2usize;
    loop {
        while d.get(at) == Some(&0xFF) && d.get(at + 1) == Some(&0xFF) {
            at += 1;
        }
        if d.get(at) != Some(&0xFF) {
            return Err(DAMAGED.into());
        }
        let m = *d.get(at + 1).ok_or(CUT)?;
        match m {
            0x00 | 0x01 | 0xD0..=0xD8 => at += 2,
            0xD9 | 0xDA => return Err(DAMAGED.into()),
            _ => {
                let len = be16(d, at + 2).ok_or(CUT)? as usize;
                if (0xC0..=0xCF).contains(&m) && !matches!(m, 0xC4 | 0xC8 | 0xCC) {
                    let h = be16(d, at + 5).ok_or(CUT)?;
                    let w = be16(d, at + 7).ok_or(CUT)?;
                    return Ok((w, h));
                }
                if len < 2 {
                    return Err(DAMAGED.into());
                }
                at += 2 + len;
            }
        }
    }
}

fn jpeg(d: &[u8]) -> Result<(u32, u32), String> {
    let size = jpeg_size(d)?;
    // A whole JPEG ends with the end-of-image marker, possibly followed by a little padding.
    let tail = &d[d.len().saturating_sub(1024)..];
    if !tail.windows(2).any(|w| w == [0xFF, 0xD9]) {
        return Err(CUT.into());
    }
    Ok(size)
}

fn gif(d: &[u8]) -> Result<(u32, u32), String> {
    let w = le16(d, 6).ok_or(DAMAGED)?;
    let h = le16(d, 8).ok_or(DAMAGED)?;
    let end = d.iter().rposition(|b| *b != 0).ok_or(DAMAGED)?;
    if d[end] != 0x3B {
        return Err(CUT.into());
    }
    Ok((w, h))
}

fn webp_size(d: &[u8]) -> Option<(u32, u32)> {
    match d.get(12..16)? {
        b"VP8 " => {
            if d.get(23..26)? != [0x9D, 0x01, 0x2A] {
                return None;
            }
            Some((le16(d, 26)? & 0x3FFF, le16(d, 28)? & 0x3FFF))
        }
        b"VP8L" => {
            if *d.get(20)? != 0x2F {
                return None;
            }
            let bits = le32(d, 21)?;
            Some(((bits & 0x3FFF) + 1, ((bits >> 14) & 0x3FFF) + 1))
        }
        b"VP8X" => Some((le24(d, 24)? + 1, le24(d, 27)? + 1)),
        _ => None,
    }
}

fn webp(d: &[u8]) -> Result<(u32, u32), String> {
    let (w, h) = webp_size(d).ok_or(DAMAGED)?;
    let riff = le32(d, 4).ok_or(DAMAGED)? as usize;
    if d.len() < riff.saturating_add(8) {
        return Err(CUT.into());
    }
    Ok((w, h))
}

fn bmp_size(d: &[u8]) -> Option<(u32, u32)> {
    match le32(d, 14)? {
        12 => Some((le16(d, 18)?, le16(d, 20)?)),
        n if n >= 40 => {
            let w = i32::from_le_bytes(d.get(18..22)?.try_into().ok()?);
            let h = i32::from_le_bytes(d.get(22..26)?.try_into().ok()?);
            Some((w.unsigned_abs(), h.unsigned_abs()))
        }
        _ => None,
    }
}

fn bmp(d: &[u8]) -> Result<(u32, u32), String> {
    let (w, h) = bmp_size(d).ok_or(DAMAGED)?;
    let declared = le32(d, 2).ok_or(DAMAGED)? as usize;
    let pixels_at = le32(d, 10).ok_or(DAMAGED)? as usize;
    if (declared != 0 && d.len() < declared) || pixels_at > d.len() {
        return Err(CUT.into());
    }
    Ok((w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn png_bytes(w: u32, h: u32) -> Vec<u8> {
        let mut d = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        d.extend_from_slice(&13u32.to_be_bytes());
        d.extend_from_slice(b"IHDR");
        d.extend_from_slice(&w.to_be_bytes());
        d.extend_from_slice(&h.to_be_bytes());
        d.extend_from_slice(&[8, 2, 0, 0, 0]);
        d.extend_from_slice(&[0; 4]);
        d.extend_from_slice(&0u32.to_be_bytes());
        d.extend_from_slice(b"IEND");
        d.extend_from_slice(&[0xAE, 0x42, 0x60, 0x82]);
        d
    }

    #[test]
    fn types_come_from_the_first_bytes() {
        assert_eq!(
            sniff(&png_bytes(1, 1)),
            Some(Sniffed::Image(ImageKind::Png))
        );
        assert_eq!(sniff(b"%PDF-1.7\n"), Some(Sniffed::Pdf));
        assert_eq!(sniff(b"%PDF-x"), None);
        assert_eq!(sniff(b"<svg xmlns="), None);
        assert_eq!(sniff(b"plain text here"), None);
        assert_eq!(
            sniff(b"GIF89a\x01\x00"),
            Some(Sniffed::Image(ImageKind::Gif))
        );
        assert_eq!(sniff(b"PK\x03\x04rest"), Some(Sniffed::Zip));
    }

    #[test]
    fn a_png_gives_its_size_and_a_cut_one_is_refused() {
        let d = png_bytes(640, 480);
        let i = image_info(ImageKind::Png, &d).unwrap();
        assert_eq!((i.width, i.height), (640, 480));
        let cut = &d[..d.len() - 8];
        assert!(
            image_info(ImageKind::Png, cut)
                .unwrap_err()
                .contains("ends too early")
        );
        assert!(image_info(ImageKind::Png, &d[..20]).is_err());
    }

    #[test]
    fn a_huge_size_in_the_header_is_refused_without_decoding() {
        let d = png_bytes(60_000, 60_000);
        let e = image_info(ImageKind::Png, &d).unwrap_err();
        assert!(e.contains("not read"), "{e}");
        let d = png_bytes(20_000, 20_000);
        assert!(
            image_info(ImageKind::Png, &d)
                .unwrap_err()
                .contains("megapixels")
        );
        let d = png_bytes(0, 10);
        assert!(image_info(ImageKind::Png, &d).is_err());
    }

    #[test]
    fn jpeg_gif_webp_and_bmp_headers_are_read() {
        // A JPEG: SOI, a start-of-frame for 30 high and 20 wide, EOI.
        let mut j = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0, 0];
        j.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x0B, 8, 0, 30, 0, 20, 1, 1, 0x11, 0]);
        j.extend_from_slice(&[0xFF, 0xD9]);
        let i = image_info(ImageKind::Jpeg, &j).unwrap();
        assert_eq!((i.width, i.height), (20, 30));
        assert!(image_info(ImageKind::Jpeg, &j[..j.len() - 2]).is_err());
        // A GIF.
        let mut g = b"GIF89a".to_vec();
        g.extend_from_slice(&[7, 0, 9, 0, 0, 0, 0]);
        g.push(0x3B);
        let i = image_info(ImageKind::Gif, &g).unwrap();
        assert_eq!((i.width, i.height), (7, 9));
        assert!(image_info(ImageKind::Gif, &g[..g.len() - 1]).is_err());
        // A lossless WebP of 5 x 6.
        let mut w = b"RIFF".to_vec();
        w.extend_from_slice(&22u32.to_le_bytes());
        w.extend_from_slice(b"WEBPVP8L");
        w.extend_from_slice(&10u32.to_le_bytes());
        w.push(0x2F);
        let bits: u32 = 4 | (5 << 14);
        w.extend_from_slice(&bits.to_le_bytes());
        w.extend_from_slice(&[0; 5]);
        let i = image_info(ImageKind::Webp, &w).unwrap();
        assert_eq!((i.width, i.height), (5, 6));
        assert!(image_info(ImageKind::Webp, &w[..w.len() - 4]).is_err());
        // A BMP of 3 x 2.
        let mut b = b"BM".to_vec();
        b.extend_from_slice(&66u32.to_le_bytes());
        b.extend_from_slice(&[0; 4]);
        b.extend_from_slice(&54u32.to_le_bytes());
        b.extend_from_slice(&40u32.to_le_bytes());
        b.extend_from_slice(&3i32.to_le_bytes());
        b.extend_from_slice(&(-2i32).to_le_bytes());
        b.resize(66, 0);
        let i = image_info(ImageKind::Bmp, &b).unwrap();
        assert_eq!((i.width, i.height), (3, 2));
        assert!(image_info(ImageKind::Bmp, &b[..60]).is_err());
    }

    #[test]
    fn garbage_after_a_valid_start_never_panics() {
        for kind in [
            ImageKind::Png,
            ImageKind::Jpeg,
            ImageKind::Gif,
            ImageKind::Webp,
            ImageKind::Bmp,
        ] {
            for len in 0..40 {
                let d: Vec<u8> = (0..len).map(|i| (i * 37 + 11) as u8).collect();
                let _ = image_info(kind, &d);
            }
        }
    }
}

#[cfg(test)]
mod header_tests {
    use super::*;

    fn bytes(parts: &[&[u8]]) -> Vec<u8> {
        parts.concat()
    }

    fn jpeg_of(between: &[u8]) -> Vec<u8> {
        bytes(&[
            &[0xFF, 0xD8],
            between,
            &[0xFF, 0xC0, 0, 11, 8, 0, 3, 0, 4, 1, 1, 0x11, 0],
            &[0xFF, 0xD9],
        ])
    }

    fn webp(chunk: &[u8; 4], rest: &[u8]) -> Vec<u8> {
        let mut body = bytes(&[b"WEBP", chunk, &[0; 4], rest]);
        body.resize(body.len().max(22), 0);
        bytes(&[b"RIFF", &(body.len() as u32).to_le_bytes(), &body])
    }

    fn bmp(declared: u32, pixels_at: u32, header: u32, size: &[u8]) -> Vec<u8> {
        bytes(&[
            b"BM",
            &declared.to_le_bytes(),
            &[0; 4],
            &pixels_at.to_le_bytes(),
            &header.to_le_bytes(),
            size,
        ])
    }

    #[test]
    fn each_kind_is_told_by_its_first_bytes_and_named() {
        for (head, kind, article, mime) in [
            (jpeg_of(&[]), ImageKind::Jpeg, "a JPEG", "image/jpeg"),
            (
                b"GIF87a\x02\0\x03\0;".to_vec(),
                ImageKind::Gif,
                "a GIF",
                "image/gif",
            ),
            (
                webp(b"VP8X", &[0, 0, 0, 0, 3, 0, 0, 2, 0, 0]),
                ImageKind::Webp,
                "a WebP",
                "image/webp",
            ),
            (
                bmp(0, 26, 12, &[4, 0, 3, 0, 1, 0, 24, 0]),
                ImageKind::Bmp,
                "a BMP",
                "image/bmp",
            ),
        ] {
            assert_eq!(sniff(&head), Some(Sniffed::Image(kind)), "{article}");
            assert_eq!(kind.with_article(), article);
            assert_eq!(kind.mime(), mime);
            let info = image_info(kind, &head).unwrap();
            assert!(info.width > 0 && info.height > 0, "{article}: {info:?}");
            assert_eq!(
                image_size_only(kind, &head),
                Some((info.width, info.height)),
                "{article}"
            );
        }
        // Too short to tell, or something else.
        for head in [&b"RIFF\0\0\0\0AVI "[..], b"RIFF", b"BM", b"%PDF-x", b""] {
            assert_eq!(sniff(head), None, "{head:?}");
        }
    }

    #[test]
    fn a_damaged_or_cut_header_says_which_it_is() {
        use ImageKind::{Bmp, Gif, Jpeg, Png, Webp};
        let png_head = |len: u32| {
            bytes(&[
                &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A],
                &len.to_be_bytes(),
                b"IHDR",
            ])
        };
        let damaged = "damaged";
        let cut = "ends too early";
        for (kind, data, words) in [
            (Png, png_head(12), damaged),
            (Png, png_head(13), damaged),
            (Png, bytes(&[&png_head(13), &[0, 0, 0, 4]]), damaged),
            (Png, bytes(&[&png_head(13), &[0; 8]]), cut),
            (Jpeg, vec![0xFF, 0xD8, 0x12], damaged),
            (Jpeg, vec![0xFF, 0xD8, 0xFF], cut),
            (Jpeg, vec![0xFF, 0xD8, 0xFF, 0xDA], damaged),
            (Jpeg, vec![0xFF, 0xD8, 0xFF, 0xE0], cut),
            (Jpeg, vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 1], damaged),
            (Jpeg, vec![0xFF, 0xD8, 0xFF, 0xC0, 0, 11, 8], cut),
            (Jpeg, vec![0xFF, 0xD8, 0xFF, 0xC0, 0, 11, 8, 0, 1], cut),
            (Gif, b"GIF89a\x01".to_vec(), damaged),
            (Gif, b"GIF89a\x01\0\x01".to_vec(), damaged),
            (Gif, b"GIF89a\x01\0\x01\0x".to_vec(), cut),
            (Gif, vec![0; 12], damaged),
            (Webp, b"RIFF\0\0\0\0WEBP".to_vec(), damaged),
            (Webp, webp(b"VP8 ", &[0; 10]), damaged),
            (Webp, b"RIFF\0\0\0\0WEBPVP8 \0\0\0\0".to_vec(), damaged),
            (Webp, webp(b"VP8L", &[0; 10]), damaged),
            (Webp, b"RIFF\0\0\0\0WEBPVP8L\0\0\0\0\x2f".to_vec(), damaged),
            (
                Webp,
                b"RIFF\0\0\0\0WEBPVP8X\0\0\0\0\0\0\0\0".to_vec(),
                damaged,
            ),
            (Webp, webp(b"ANIM", &[0; 10]), damaged),
            (Bmp, b"BM".to_vec(), damaged),
            (Bmp, bmp(0, 0, 20, &[0; 8]), damaged),
            (Bmp, bmp(0, 0, 40, &[1, 0]), damaged),
            (Bmp, bmp(500, 0, 12, &[1, 0, 1, 0]), cut),
            (Bmp, bmp(0, 500, 12, &[1, 0, 1, 0]), cut),
            (Gif, b"GIF89a\0\0\x01\0;".to_vec(), "0 pixels"),
        ] {
            let why = image_info(kind, &data).unwrap_err();
            assert!(why.contains(words), "{kind:?} {data:?}: {why}");
        }
        // Fill bytes and markers with no length stand before a frame.
        let data = jpeg_of(&[0xFF, 0xFF, 0x01, 0xFF, 0xD0, 0xFF, 0xC4, 0, 2]);
        let info = image_info(Jpeg, &data).unwrap();
        assert_eq!((info.width, info.height), (4, 3));
        // The older and the usual lossy and lossless forms.
        let lossy = webp(b"VP8 ", &[0, 0, 0, 0x9D, 0x01, 0x2A, 5, 0, 6, 0]);
        assert_eq!(image_size_only(Webp, &lossy), Some((5, 6)));
        let mut lossless = webp(b"VP8L", &[]);
        lossless.truncate(20);
        lossless.extend_from_slice(&[0x2F, 4, 0x40, 1, 0]);
        assert_eq!(image_size_only(Webp, &lossless), Some((5, 6)));
        let upside_down = bmp(
            0,
            26,
            40,
            &bytes(&[&7i32.to_le_bytes(), &(-8i32).to_le_bytes()]),
        );
        assert_eq!(image_info(Bmp, &upside_down).unwrap().height, 8);
    }

    #[test]
    fn a_header_that_stops_between_width_and_height_or_names_no_height_is_damaged() {
        use ImageKind::{Bmp, Gif};
        for (kind, data, words) in [
            (Bmp, bmp(0, 0, 12, &[1, 0]), "damaged"),
            (Bmp, bmp(0, 0, 40, &[1, 0, 0, 0, 1]), "damaged"),
            (Gif, b"GIF89a\x01\0\0\0;".to_vec(), "0 pixels"),
            (
                Gif,
                b"GIF89a\x01\0\xff\xff;".to_vec(),
                "more than the limit",
            ),
        ] {
            let why = image_info(kind, &data).unwrap_err();
            assert!(why.contains(words), "{kind:?} {data:?}: {why}");
        }
    }
}

#[cfg(test)]
mod last_tests {
    use super::*;

    fn webp_of(chunk: &[u8], rest: &[u8]) -> Vec<u8> {
        let mut d = b"RIFF\0\0\0\0WEBP".to_vec();
        d.extend_from_slice(chunk);
        d.extend_from_slice(&[0; 4]);
        d.extend_from_slice(rest);
        d
    }

    #[test]
    fn a_picture_cut_inside_its_size_is_said_to_be_damaged() {
        // Each of these ends in the middle of the numbers that give the size.
        for d in [
            webp_of(b"VP8 ", &[0, 0, 0, 0x9D, 0x01, 0x2A, 1]),
            webp_of(b"VP8 ", &[0, 0, 0, 0x9D, 0x01, 0x2A, 1, 0, 1]),
            webp_of(b"VP8L", &[]),
            webp_of(b"VP8L", &[0x2F, 1]),
            webp_of(b"VP8X", &[0, 0, 0, 0, 1]),
            webp_of(b"VP8X", &[0, 0, 0, 0, 1, 0, 0, 1]),
        ] {
            assert!(image_info(ImageKind::Webp, &d).is_err(), "{d:?}");
            assert_eq!(image_size_only(ImageKind::Webp, &d), None, "{d:?}");
        }
        let mut bmp = b"BM".to_vec();
        bmp.resize(14, 0);
        for (header, rest) in [
            (12u32, vec![]),
            (12, vec![3, 0]),
            (40, vec![]),
            (40, vec![3, 0, 0, 0]),
        ] {
            let mut d = bmp.clone();
            d.extend_from_slice(&header.to_le_bytes());
            d.extend_from_slice(&rest);
            assert!(image_info(ImageKind::Bmp, &d).is_err(), "{d:?}");
            assert_eq!(image_size_only(ImageKind::Bmp, &d), None, "{d:?}");
        }
    }

    #[test]
    fn an_old_bmp_header_gives_its_size() {
        let mut d = b"BM".to_vec();
        d.resize(14, 0);
        d.extend_from_slice(&12u32.to_le_bytes());
        d.extend_from_slice(&[3, 0, 2, 0, 1, 0, 24, 0]);
        let i = image_info(ImageKind::Bmp, &d).unwrap();
        assert_eq!((i.width, i.height), (3, 2));
    }

    #[test]
    fn a_png_that_ends_between_two_chunks_is_cut_off() {
        let whole = super::tests::png_bytes(2, 2);
        // Without the last chunk, `IEND`.
        let e = image_info(ImageKind::Png, &whole[..whole.len() - 12]).unwrap_err();
        assert!(e.contains("cut off"), "{e}");
    }

    /// A lock that another program holds on a file makes it opened but not
    /// read.
    #[cfg(windows)]
    #[test]
    fn a_file_locked_by_another_program_gives_no_first_bytes() {
        use std::io::BufRead;
        use std::process::{Command, Stdio};
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.png");
        std::fs::write(&p, super::tests::png_bytes(1, 1)).unwrap();
        let script = format!(
            "$f = [IO.File]::Open('{}', 'Open', 'Read', 'ReadWrite'); $f.Lock(0, 8); [Console]::Out.WriteLine('held'); [Console]::Out.Flush(); $null = [Console]::In.ReadLine()",
            p.to_string_lossy().replace('\'', "''")
        );
        let mut child = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        std::io::BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let head = head_of(&p);
        // Its input ends, so it ends by itself.
        drop(child.stdin.take());
        child.wait().unwrap();
        assert_eq!(line.trim(), "held");
        assert!(head.is_err(), "{head:?}");
        assert!(head_of(&p).is_ok());
    }
}
