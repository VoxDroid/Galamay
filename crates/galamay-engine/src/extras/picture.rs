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
    let right = raw.width != 0 && raw.height != 0 && expected == Some(raw.rgba.len());
    right
        .then(|| RgbaImage::from_raw(raw.width, raw.height, raw.rgba.clone()))
        .flatten()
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
        .map(|()| out)
        .map_err(|e| format!("the picture could not be encoded ({e})"))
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

/// The sides tried, from `first` down, three quarters each time.
fn sides(first: u32) -> impl Iterator<Item = u32> {
    std::iter::successors(Some(first), |side| Some(side * 3 / 4))
}

/// The picture to send and its preview, or the sentence that says which of
/// the two could not be made.
pub(crate) fn prepared(raw: &RawImage) -> Result<(Picture, String), String> {
    prepared_within(raw, MAX_IMAGE_PREVIEW_BASE64)
}

fn prepared_within(raw: &RawImage, most_preview: usize) -> Result<(Picture, String), String> {
    let pic = picture(raw).map_err(|e| format!("Galamay could not prepare the picture: {e}."))?;
    let thumb = thumbnail(&pic.png, most_preview)
        .map_err(|e| format!("Galamay could not prepare the preview: {e}."))?;
    Ok((pic, thumb))
}

/// The picture to send: scaled down to [`SCREEN_MAX_SIDE`] on its longest
/// side, and further while its PNG is larger than [`SCREEN_MAX_BYTES`].
pub(crate) fn picture(raw: &RawImage) -> Result<Picture, String> {
    picture_within(raw, SCREEN_MAX_BYTES)
}

fn picture_within(raw: &RawImage, most: usize) -> Result<Picture, String> {
    let full = to_image(raw)?;
    let original = full.dimensions();
    sides(SCREEN_MAX_SIDE)
        .take(8)
        .map(|side| {
            let img = fit(&full, side);
            png_of(&img).map(|png| (img.dimensions(), png))
        })
        .find(|made| !made.as_ref().is_ok_and(|(_, png)| png.len() > most))
        .unwrap_or_else(|| {
            Err("the picture is too large to send even after it was scaled down".to_owned())
        })
        .map(|(sent, png)| Picture {
            png,
            width: sent.0,
            height: sent.1,
            original: (sent != original).then_some(original),
        })
}

/// A small PNG of the picture that will be sent, as base64 of at most `most`
/// characters.
pub(crate) fn thumbnail(png: &[u8], most: usize) -> Result<String, String> {
    let img = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .map_err(|e| format!("the preview could not be made ({e})"))?
        .to_rgba8();
    sides(THUMB_SIDE)
        .take(6)
        .map(|side| {
            png_of(&fit(&img, side))
                .map(|small| base64::engine::general_purpose::STANDARD.encode(small))
        })
        .find(|made| !made.as_ref().is_ok_and(|b64| b64.len() > most))
        .unwrap_or_else(|| Err("the preview is too large to show".to_owned()))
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
        let t = thumbnail(&p.png, MAX_IMAGE_PREVIEW_BASE64).unwrap();
        assert!(t.len() <= MAX_IMAGE_PREVIEW_BASE64);
        let bytes = base64::engine::general_purpose::STANDARD.decode(t).unwrap();
        let img = image::load_from_memory(&bytes).unwrap();
        assert!(img.width().max(img.height()) <= THUMB_SIDE);
    }

    #[test]
    fn a_picture_or_preview_that_stays_too_large_is_refused_with_the_reason() {
        let why = picture_within(&raw(600, 400), 40).err().unwrap();
        assert!(why.contains("too large to send even after"), "{why}");
        let p = picture(&raw(600, 400)).unwrap();
        let why = thumbnail(&p.png, 40).unwrap_err();
        assert_eq!(why, "the preview is too large to show");
        let why = prepared_within(&raw(600, 400), 40).err().unwrap();
        assert_eq!(
            why,
            "Galamay could not prepare the preview: the preview is too large to show."
        );
        let why = prepared(&raw(0, 0)).err().unwrap();
        assert!(
            why.starts_with("Galamay could not prepare the picture: "),
            "{why}"
        );
    }

    #[test]
    fn a_picture_that_cannot_be_written_as_png_says_so() {
        let why = png_of(&RgbaImage::new(0, 0)).unwrap_err();
        assert!(
            why.starts_with("the picture could not be encoded ("),
            "{why}"
        );
    }
}
