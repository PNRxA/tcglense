//! The wire raster: what the SPA composes in a canvas and uploads, and what the device
//! streams straight into ESC/POS `GS v 0`.
//!
//! 1 bit per pixel, row-major, the most significant bit the leftmost pixel, `1` = black
//! (burn), `0` = white. The width is exactly [`WIDTH_DOTS`] (so a row is
//! [`BYTES_PER_ROW`] bytes), the height 1..=[`MAX_HEIGHT_DOTS`], and the byte length exactly
//! `BYTES_PER_ROW × height` — nothing else is accepted.

use base64::Engine;

use crate::error::AppError;

/// The print head's width in dots (58 mm paper at 203 dpi).
pub const WIDTH_DOTS: i32 = 384;

/// Bytes per raster row.
pub const BYTES_PER_ROW: usize = (WIDTH_DOTS / 8) as usize;

/// The tallest raster accepted (~20 cm of paper).
pub const MAX_HEIGHT_DOTS: i32 = 1600;

/// The largest raster in bytes.
pub const MAX_RASTER_BYTES: usize = BYTES_PER_ROW * MAX_HEIGHT_DOTS as usize;

/// The largest chunk one raster read returns.
pub const MAX_CHUNK_BYTES: usize = 16 * 1024;

/// Validate the declared geometry and decode the standard-base64 `raster` against it.
/// Every failure is a `422`.
pub fn decode(width: i32, height: i32, raster_base64: &str) -> Result<Vec<u8>, AppError> {
    if width != WIDTH_DOTS {
        return Err(AppError::Validation(format!(
            "width must be exactly {WIDTH_DOTS}"
        )));
    }
    if !(1..=MAX_HEIGHT_DOTS).contains(&height) {
        return Err(AppError::Validation(format!(
            "height must be between 1 and {MAX_HEIGHT_DOTS}"
        )));
    }
    let expected = BYTES_PER_ROW * height as usize;
    // Cheap pre-check before decoding: standard base64 of `expected` bytes is exactly this
    // long (padded), so anything far off is refused without allocating.
    if raster_base64.len() > expected.div_ceil(3) * 4 + 4 {
        return Err(AppError::Validation(
            "raster size does not match width × height".to_string(),
        ));
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(raster_base64.trim())
        .map_err(|_| AppError::Validation("raster is not valid base64".to_string()))?;
    if bytes.len() != expected {
        return Err(AppError::Validation(
            "raster size does not match width × height".to_string(),
        ));
    }
    Ok(bytes)
}

/// The byte range a raster read serves: `offset` (default 0) and `limit`. With neither
/// parameter it is the whole raster; with either, `limit` defaults to and is capped at
/// [`MAX_CHUNK_BYTES`]. `None` when `offset` is at or past the end (the `416`).
pub fn chunk_range(len: usize, offset: Option<u64>, limit: Option<u64>) -> Option<(usize, usize)> {
    let whole = offset.is_none() && limit.is_none();
    let start = usize::try_from(offset.unwrap_or(0)).ok()?;
    if start >= len {
        return None;
    }
    let max = if whole {
        len - start
    } else {
        usize::try_from(limit.unwrap_or(MAX_CHUNK_BYTES as u64))
            .unwrap_or(MAX_CHUNK_BYTES)
            .min(MAX_CHUNK_BYTES)
    };
    let end = start.saturating_add(max).min(len);
    Some((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b64(bytes: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(bytes)
    }

    #[test]
    fn a_well_formed_raster_decodes_to_its_bytes() {
        let raw: Vec<u8> = (0..BYTES_PER_ROW * 3).map(|i| i as u8).collect();
        assert_eq!(decode(384, 3, &b64(&raw)).unwrap(), raw);
        let tallest = vec![0xFFu8; MAX_RASTER_BYTES];
        assert_eq!(
            decode(384, MAX_HEIGHT_DOTS, &b64(&tallest)).unwrap().len(),
            MAX_RASTER_BYTES
        );
    }

    #[test]
    fn geometry_size_and_encoding_errors_are_422() {
        let row = vec![0u8; BYTES_PER_ROW];
        for (width, height, body) in [
            (383, 1, b64(&row)),
            (385, 1, b64(&row)),
            (384, 0, String::new()),
            (384, MAX_HEIGHT_DOTS + 1, b64(&row)),
            (384, 2, b64(&row)),
            (384, 1, b64(&[0u8; BYTES_PER_ROW + 1])),
            (384, 1, "not base64!!".to_string()),
            (384, 1, "A".repeat(10_000)),
        ] {
            assert!(
                matches!(decode(width, height, &body), Err(AppError::Validation(_))),
                "{width}×{height}"
            );
        }
    }

    #[test]
    fn chunk_ranges_cover_whole_and_paged_reads() {
        assert_eq!(chunk_range(100, None, None), Some((0, 100)));
        assert_eq!(chunk_range(40_000, None, None), Some((0, 40_000)));
        assert_eq!(chunk_range(40_000, Some(0), None), Some((0, 16_384)));
        assert_eq!(chunk_range(40_000, None, Some(99_999)), Some((0, 16_384)));
        assert_eq!(
            chunk_range(40_000, Some(32_768), Some(16_384)),
            Some((32_768, 40_000))
        );
        assert_eq!(chunk_range(100, Some(10), Some(5)), Some((10, 15)));
        assert_eq!(chunk_range(100, Some(10), Some(0)), Some((10, 10)));
        assert_eq!(chunk_range(100, Some(100), None), None);
        assert_eq!(chunk_range(100, Some(u64::MAX), None), None);
    }
}
