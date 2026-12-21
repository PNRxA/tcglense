//! Where the card goes on the upright canvas. Pure.

/// The card's rectangle on the canvas, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub left: usize,
    pub top: usize,
    pub width: usize,
    pub height: usize,
}

/// The largest rectangle of `image`'s aspect inside `canvas`, centred (an odd leftover pixel
/// goes right / below). Never empty, however extreme the aspect.
pub fn contain(image: (usize, usize), canvas: (usize, usize)) -> Rect {
    let (iw, ih) = (image.0.max(1) as f64, image.1.max(1) as f64);
    let scale = (canvas.0 as f64 / iw).min(canvas.1 as f64 / ih);
    let side =
        |image: f64, canvas: usize| ((image * scale).round() as usize).clamp(1.min(canvas), canvas);
    let (width, height) = (side(iw, canvas.0), side(ih, canvas.1));
    Rect {
        left: (canvas.0 - width) / 2,
        top: (canvas.1 - height) / 2,
        width,
        height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: usize, top: usize, width: usize, height: usize) -> Rect {
        Rect {
            left,
            top,
            width,
            height,
        }
    }

    #[test]
    fn a_card_is_letterboxed_or_pillarboxed_centred() {
        // Scryfall's `large` card on a portrait e-reader: full width, bars above and below.
        assert_eq!(
            contain((672, 936), (480, 800)),
            rect(0, 65, 480, 669),
            "131 spare rows: 65 above, 66 below"
        );
        // …and on the same panel held landscape: full height, bars either side.
        assert_eq!(contain((672, 936), (800, 480)), rect(227, 0, 345, 480));
        // Same aspect fills it; a small image is scaled up.
        assert_eq!(contain((50, 100), (100, 200)), rect(0, 0, 100, 200));
    }

    #[test]
    fn an_extreme_aspect_never_vanishes_or_overflows() {
        assert_eq!(contain((10_000, 1), (100, 100)), rect(0, 49, 100, 1));
        assert_eq!(contain((1, 10_000), (100, 100)), rect(49, 0, 1, 100));
    }
}
