//! The pictures of `screen.capture`: scaling to the size cap, PNG encoding
//! and the small preview the approval shows.

use base64::Engine as _;
use galamay_protocol::extras::{SCREEN_MAX_BYTES, SCREEN_MAX_SIDE};
use galamay_protocol::wire::MAX_IMAGE_PREVIEW_BASE64;
use image::imageops::FilterType;
use image::{ImageEncoder, RgbaImage, codecs::png::PngEncoder};

use super::RawImage;

/// The longest side of the preview, in pixels.
const THUMB_SIDE: u32 = 280;

/// A picture ready to send: PNG bytes and the size they hold.
#[derive(Debug, Clone)]
pub(crate) struct Picture {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// What it was scaled down from, when it was.
    pub original: Option<(u32, u32)>,
}

fn to_image(raw: &RawImage) -> Result<RgbaImage, String> {
    let expected = (raw.width as usize)
        .checked_mul(raw.height as usize)
        .and_then(|n| n.checked_mul(4));
    if raw.width == 0 || raw.height == 0 || expected != Some(raw.rgba.len()) {
        return Err("the screen gave a picture of an unexpected size".to_owned());
    }
    RgbaImage::from_raw(raw.width, raw.height, raw.rgba.clone())
        .ok_or_else(|| "the screen gave a picture of an unexpected size".to_owned())
}

fn png_of(img: &RgbaImage) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    PngEncoder::new(&mut out)
        .write_image(
            img.as_raw(),
            img.width(),
            img.height(),
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|e| format!("the picture could not be encoded ({e})"))?;
    Ok(out)
}

fn fit(img: &RgbaImage, side: u32) -> RgbaImage {
    let (w, h) = img.dimensions();
    let longest = w.max(h);
    if longest <= side {
        return img.clone();
    }
    let nw = ((u64::from(w) * u64::from(side)) / u64::from(longest)).max(1) as u32;
    let nh = ((u64::from(h) * u64::from(side)) / u64::from(longest)).max(1) as u32;
    image::imageops::resize(img, nw, nh, FilterType::Triangle)
}

/// The picture to send: scaled down to [`SCREEN_MAX_SIDE`] on its longest
/// side, and further while its PNG is larger than [`SCREEN_MAX_BYTES`].
pub(crate) fn picture(raw: &RawImage) -> Result<Picture, String> {
    let full = to_image(raw)?;
    let (ow, oh) = full.dimensions();
    let mut side = SCREEN_MAX_SIDE;
    let mut img = fit(&full, side);
    for _ in 0..8 {
        let png = png_of(&img)?;
        if png.len() <= SCREEN_MAX_BYTES {
            let scaled = img.dimensions() != (ow, oh);
            return Ok(Picture {
                png,
                width: img.width(),
                height: img.height(),
                original: scaled.then_some((ow, oh)),
            });
        }
        side = side * 3 / 4;
        img = fit(&full, side);
    }
    Err("the picture is too large to send even after it was scaled down".to_owned())
}

/// A small PNG of the picture that will be sent, as base64.
pub(crate) fn thumbnail(png: &[u8]) -> Result<String, String> {
    let img = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .map_err(|e| format!("the preview could not be made ({e})"))?
        .to_rgba8();
    let mut side = THUMB_SIDE;
    for _ in 0..6 {
        let small = fit(&img, side);
        let b64 = base64::engine::general_purpose::STANDARD.encode(png_of(&small)?);
        if b64.len() <= MAX_IMAGE_PREVIEW_BASE64 {
            return Ok(b64);
        }
        side = side * 3 / 4;
    }
    Err("the preview is too large to show".to_owned())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn raw(w: u32, h: u32) -> RawImage {
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                rgba.extend_from_slice(&[
                    (x % 251) as u8,
                    (y % 241) as u8,
                    ((x + y) % 13) as u8,
                    255,
                ]);
            }
        }
        RawImage {
            width: w,
            height: h,
            rgba,
        }
    }

    #[test]
    fn a_small_picture_is_sent_as_it_is() {
        let p = picture(&raw(64, 32)).unwrap();
        assert_eq!((p.width, p.height), (64, 32));
        assert!(p.original.is_none());
        assert_eq!(&p.png[1..4], b"PNG");
    }

    #[test]
    fn a_large_picture_is_scaled_down_to_the_side_cap() {
        let p = picture(&raw(5_120, 200)).unwrap();
        assert_eq!(p.width, SCREEN_MAX_SIDE);
        assert_eq!(p.original, Some((5_120, 200)));
        assert!(p.png.len() <= SCREEN_MAX_BYTES);
    }

    #[test]
    fn a_picture_of_the_wrong_size_is_refused() {
        let mut r = raw(4, 4);
        r.rgba.pop();
        assert!(picture(&r).is_err());
        assert!(
            picture(&RawImage {
                width: 0,
                height: 5,
                rgba: vec![]
            })
            .is_err()
        );
    }

    #[test]
    fn the_preview_is_small_and_is_a_png() {
        let p = picture(&raw(1_600, 900)).unwrap();
        let t = thumbnail(&p.png).unwrap();
        assert!(t.len() <= MAX_IMAGE_PREVIEW_BASE64);
        let bytes = base64::engine::general_purpose::STANDARD.decode(t).unwrap();
        let img = image::load_from_memory(&bytes).unwrap();
        assert!(img.width().max(img.height()) <= THUMB_SIDE);
    }
}
