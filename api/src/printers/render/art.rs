//! A card's art crop for the print: decoded (bounded) from the bytes the image cache serves,
//! centre-cropped to cover its box, converted to luminance and dithered. CPU work — the
//! caller runs it on the blocking pool. The card displays (`crate::card_displays::render`)
//! decode and resample a whole card image through the same type.

use std::io::Cursor;

use image::{ImageReader, Limits, RgbaImage, imageops::FilterType};

use super::{bitmap::Bitmap, dither::dither_luminance};

/// The largest art image decoded (Scryfall's `art_crop` is ~626 × 457).
const MAX_ART_DIMENSION: u32 = 4096;
/// The decoder's allocation cap.
const MAX_ART_ALLOC_BYTES: u64 = 96 * 1024 * 1024;

/// A decoded art image.
#[derive(Clone)]
pub struct ArtImage(RgbaImage);

impl ArtImage {
    pub fn from_rgba(image: RgbaImage) -> Option<Self> {
        (image.width() > 0 && image.height() > 0).then_some(Self(image))
    }

    /// Decode `bytes` (JPEG / PNG / WebP — whatever the image cache served), within bounds;
    /// `None` for anything that does not decode.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let mut reader = ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .ok()?;
        let mut limits = Limits::default();
        limits.max_image_width = Some(MAX_ART_DIMENSION);
        limits.max_image_height = Some(MAX_ART_DIMENSION);
        limits.max_alloc = Some(MAX_ART_ALLOC_BYTES);
        reader.limits(limits);
        Self::from_rgba(reader.decode().ok()?.to_rgba8())
    }

    /// Width over height.
    pub fn aspect(&self) -> f32 {
        self.0.width() as f32 / self.0.height() as f32
    }

    /// `(width, height)` in pixels.
    pub fn dimensions(&self) -> (usize, usize) {
        (self.0.width() as usize, self.0.height() as usize)
    }

    /// The **whole** image resampled to `w × h`, as 0..255 luminance like
    /// [`Self::luminance`] — keeping the aspect is the caller's job.
    pub fn stretched(&self, w: usize, h: usize) -> Vec<f32> {
        resample(&self.0, w, h)
    }

    /// Centre-cropped to cover `w × h`, resampled, as 0..255 luminance — Rec. 709 weights,
    /// alpha composited over white paper.
    pub fn luminance(&self, w: usize, h: usize) -> Vec<f32> {
        let (iw, ih) = (self.0.width() as f32, self.0.height() as f32);
        let scale = (w as f32 / iw).max(h as f32 / ih);
        let (sw, sh) = ((w as f32 / scale).min(iw), (h as f32 / scale).min(ih));
        let (sx, sy) = ((iw - sw) / 2.0, (ih - sh) / 2.0);
        let crop = image::imageops::crop_imm(
            &self.0,
            sx.round() as u32,
            sy.round() as u32,
            (sw.round() as u32).max(1),
            (sh.round() as u32).max(1),
        )
        .to_image();
        resample(&crop, w, h)
    }

    /// The art dithered into a `w × h` bitmap.
    pub fn dithered(&self, w: usize, h: usize) -> Bitmap {
        dither_luminance(&self.luminance(w, h), w, h)
    }
}

/// `image` resampled to `w × h`, as 0..255 luminance over white paper.
fn resample(image: &RgbaImage, w: usize, h: usize) -> Vec<f32> {
    image::imageops::resize(image, w as u32, h as u32, FilterType::CatmullRom)
        .pixels()
        .map(|p| {
            let [r, g, b, a] = p.0;
            let lum = 0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b);
            let alpha = f32::from(a) / 255.0;
            lum * alpha + 255.0 * (1.0 - alpha)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn garbage_does_not_decode_and_a_png_does() {
        assert!(ArtImage::decode(b"not an image").is_none());
        let mut png = Vec::new();
        let image = RgbaImage::from_pixel(8, 4, image::Rgba([0, 0, 0, 255]));
        image::DynamicImage::ImageRgba8(image)
            .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let art = ArtImage::decode(&png).expect("decodes");
        assert_eq!(art.aspect(), 2.0);
        // A black image covering a box dithers to solid black.
        let bits = art.dithered(16, 16);
        assert!(bits.bits.iter().all(|b| *b == 1));
    }

    #[test]
    fn transparent_pixels_print_as_paper() {
        let art = ArtImage::from_rgba(RgbaImage::from_pixel(4, 4, image::Rgba([0, 0, 0, 0])))
            .expect("non-empty");
        assert!(
            art.luminance(4, 4)
                .iter()
                .all(|v| (*v - 255.0).abs() < 0.01)
        );
    }
}
