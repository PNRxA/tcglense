//! Packing darkness levels into the wire raster. Pure.

use crate::card_displays::panel::Panel;

/// `levels` (native scan order, one per pixel, 0 = white) into [`Panel::size`] bytes:
/// row-major, the most significant bit (or pair) the leftmost pixel, each row padded with
/// zeros to a whole byte.
pub fn pack(levels: &[u8], panel: Panel) -> Vec<u8> {
    let (width, bits, row_bytes) = (panel.width as usize, panel.bits as usize, panel.row_bytes());
    let mut bytes = vec![0u8; panel.size()];
    for (row, out) in levels
        .chunks_exact(width)
        .zip(bytes.chunks_exact_mut(row_bytes))
    {
        for (x, level) in row.iter().enumerate() {
            let bit = x * bits;
            out[bit / 8] |= level << (8 - bits - bit % 8);
        }
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_bit_rows_are_msb_left_and_padded_with_zeros() {
        // 67 wide: nine bytes a row, the last holding three pixels.
        let panel = Panel::new(67, 64, 1, 0).unwrap();
        let mut levels = vec![0u8; 67 * 64];
        levels[0] = 1;
        levels[9] = 1;
        levels[66] = 1;
        levels[67] = 1;
        let bytes = pack(&levels, panel);
        assert_eq!(bytes.len(), 9 * 64);
        assert_eq!(bytes[..9], [0x80, 0x40, 0, 0, 0, 0, 0, 0, 0x20]);
        assert_eq!(bytes[9], 0x80, "the next row starts on a fresh byte");
        let black = pack(&vec![1u8; 67 * 64], panel);
        assert!(black.chunks(9).all(|row| row[8] == 0b1110_0000));
    }

    #[test]
    fn two_bit_rows_are_msb_pair_left_with_darkness_values() {
        // 66 wide: seventeen bytes a row, the last holding two pixels.
        let panel = Panel::new(66, 64, 2, 0).unwrap();
        let mut levels = vec![0u8; 66 * 64];
        levels[..5].copy_from_slice(&[0, 1, 2, 3, 3]);
        levels[65] = 2;
        levels[66] = 1;
        let bytes = pack(&levels, panel);
        assert_eq!(bytes.len(), 17 * 64);
        assert_eq!(bytes[0], 0b00_01_10_11);
        assert_eq!(bytes[1], 0b11_00_00_00);
        assert_eq!(bytes[16], 0b00_10_00_00);
        assert_eq!(bytes[17], 0b01_00_00_00);
    }
}
