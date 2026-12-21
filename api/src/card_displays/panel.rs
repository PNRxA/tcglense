//! The panel a card display describes on every state poll: exactly the raster the server
//! renders for it. Pure.

use crate::error::AppError;

/// Bounds of one side, in pixels.
pub const MIN_SIDE: i64 = 64;
pub const MAX_SIDE: i64 = 1600;
/// The most pixels one raster may have.
pub const MAX_PIXELS: i64 = 1_000_000;

/// A validated panel. `width × height` is the raster in the panel's **native scan order**;
/// the card is composed upright and turned clockwise by `rotation` degrees to get there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Panel {
    pub width: u32,
    pub height: u32,
    /// Grey depth: 1 or 2 bits per pixel.
    pub bits: u32,
    /// 0, 90, 180 or 270.
    pub rotation: u32,
}

/// What a preview renders for before the display's first state poll.
pub const DEFAULT_PANEL: Panel = Panel {
    width: 480,
    height: 800,
    bits: 1,
    rotation: 0,
};

impl Panel {
    /// `422` unless every value is in bounds.
    pub fn new(width: i64, height: i64, bits: i64, rotation: i64) -> Result<Self, AppError> {
        let sides = MIN_SIDE..=MAX_SIDE;
        if !sides.contains(&width) || !sides.contains(&height) {
            return Err(AppError::Validation(format!(
                "width and height must each be between {MIN_SIDE} and {MAX_SIDE}"
            )));
        }
        if width * height > MAX_PIXELS {
            return Err(AppError::Validation(format!(
                "width × height must be at most {MAX_PIXELS}"
            )));
        }
        if !matches!(bits, 1 | 2) {
            return Err(AppError::Validation("bits must be 1 or 2".to_string()));
        }
        if !matches!(rotation, 0 | 90 | 180 | 270) {
            return Err(AppError::Validation(
                "rotation must be 0, 90, 180 or 270".to_string(),
            ));
        }
        // In range by the checks above, so these casts are lossless.
        Ok(Self {
            width: width as u32,
            height: height as u32,
            bits: bits as u32,
            rotation: rotation as u32,
        })
    }

    /// The upright canvas the card is composed on: the sides swap for a quarter turn.
    pub fn upright(self) -> (u32, u32) {
        match self.rotation {
            90 | 270 => (self.height, self.width),
            _ => (self.width, self.height),
        }
    }

    /// Bytes per raster row: each row is padded to a whole byte.
    pub fn row_bytes(self) -> usize {
        (self.width as usize * self.bits as usize).div_ceil(8)
    }

    /// The whole raster in bytes.
    pub fn size(self) -> usize {
        self.row_bytes() * self.height as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_are_the_contracts() {
        for (w, h, bits, rotation) in [
            (64, 64, 1, 0),
            (1600, 625, 2, 270),
            (800, 480, 1, 90),
            (480, 800, 2, 180),
        ] {
            assert!(Panel::new(w, h, bits, rotation).is_ok(), "{w}×{h}");
        }
        for (w, h, bits, rotation) in [
            (63, 480, 1, 0),
            (480, 63, 1, 0),
            (1601, 480, 1, 0),
            (1600, 626, 1, 0),
            (1600, 1600, 1, 0),
            (-480, 800, 1, 0),
            (i64::MAX, i64::MAX, 1, 0),
            (480, 800, 0, 0),
            (480, 800, 3, 0),
            (480, 800, 1, 45),
            (480, 800, 1, 360),
            (480, 800, 1, -90),
        ] {
            assert!(
                matches!(
                    Panel::new(w, h, bits, rotation),
                    Err(AppError::Validation(_))
                ),
                "{w}×{h} {bits} {rotation}"
            );
        }
        let default = DEFAULT_PANEL;
        assert_eq!(
            Panel::new(480, 800, 1, 0).ok(),
            Some(default),
            "the default panel is itself valid"
        );
    }

    #[test]
    fn a_quarter_turn_swaps_the_upright_canvas_and_rows_pad_to_whole_bytes() {
        let panel = |rotation| Panel::new(800, 480, 1, rotation).unwrap();
        assert_eq!(panel(0).upright(), (800, 480));
        assert_eq!(panel(90).upright(), (480, 800));
        assert_eq!(panel(180).upright(), (800, 480));
        assert_eq!(panel(270).upright(), (480, 800));
        assert_eq!(panel(0).size(), 48_000);

        let one = Panel::new(65, 64, 1, 0).unwrap();
        assert_eq!((one.row_bytes(), one.size()), (9, 576));
        let two = Panel::new(65, 64, 2, 0).unwrap();
        assert_eq!((two.row_bytes(), two.size()), (17, 1088));
    }
}
