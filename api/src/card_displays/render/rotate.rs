//! Turning the upright canvas into the panel's native scan order. Pure.

/// `pixels` (`width × height`, row-major) turned **clockwise** by `degrees` (0, 90, 180 or
/// 270; anything else is left alone — the panel's validation admits no other). A quarter turn
/// answers a `height × width` image.
pub fn clockwise(pixels: Vec<u8>, width: usize, height: usize, degrees: u32) -> Vec<u8> {
    let at = |x: usize, y: usize| pixels[y * width + x];
    match degrees {
        // The left column, read bottom to top, becomes the top row.
        90 => (0..width)
            .flat_map(|x| (0..height).rev().map(move |y| (x, y)))
            .map(|(x, y)| at(x, y))
            .collect(),
        180 => pixels.into_iter().rev().collect(),
        // The right column, read top to bottom, becomes the top row.
        270 => (0..width)
            .rev()
            .flat_map(|x| (0..height).map(move |y| (x, y)))
            .map(|(x, y)| at(x, y))
            .collect(),
        _ => pixels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_quarter_turn_is_clockwise() {
        // 1 2 3
        // 4 5 6
        let image = vec![1, 2, 3, 4, 5, 6];
        let turned = |degrees| clockwise(image.clone(), 3, 2, degrees);
        assert_eq!(turned(0), image);
        // 4 1 / 5 2 / 6 3
        assert_eq!(turned(90), vec![4, 1, 5, 2, 6, 3]);
        assert_eq!(turned(180), vec![6, 5, 4, 3, 2, 1]);
        // 3 6 / 2 5 / 1 4
        assert_eq!(turned(270), vec![3, 6, 2, 5, 1, 4]);
        // Two quarter turns are a half turn.
        assert_eq!(clockwise(turned(90), 2, 3, 90), turned(180));
    }
}
