//! The 32 **colour identities** as a five-bit mask, the one vocabulary every section of the
//! commander landscape buckets by: `W`=1, `U`=2, `B`=4, `R`=8, `G`=16, colourless = 0.
//!
//! The wire never carries the mask — each bucket names its identity as WUBRG letters
//! ([`letters`]), in the fixed [`ORDER`]: colourless first, then by how many colours, and
//! within a count by the letters' WUBRG positions (`W` before `WU` before `WB` …), so every
//! response lists the same 32 buckets in the same order whatever the data holds.

use crate::handlers::decks::COLOUR_ORDER;

/// A colour identity as a bitmask over [`COLOUR_ORDER`] (bit *i* = the *i*-th colour).
pub(super) type Identity = u8;

/// How many identities there are: every subset of five colours.
pub(super) const COUNT: usize = 32;

/// The mask of a stored identity list (`["W", "U"]`, or the comma-joined column split).
/// A letter outside WUBRG (none exist upstream) is ignored rather than guessed at.
pub(super) fn mask<'a>(letters: impl IntoIterator<Item = &'a str>) -> Identity {
    letters.into_iter().fold(0, |mask, letter| {
        let letter = letter.trim();
        match COLOUR_ORDER
            .iter()
            .position(|colour| colour.eq_ignore_ascii_case(letter))
        {
            Some(bit) => mask | (1 << bit),
            None => mask,
        }
    })
}

/// The identity's letters in WUBRG order (`[]` for colourless).
pub(super) fn letters(identity: Identity) -> Vec<String> {
    COLOUR_ORDER
        .iter()
        .enumerate()
        .filter(|(bit, _)| identity & (1 << bit) != 0)
        .map(|(_, colour)| (*colour).to_string())
        .collect()
}

/// Every identity in wire order (see the module docs).
pub(super) fn order() -> Vec<Identity> {
    let mut all: Vec<Identity> = (0..COUNT as u8).collect();
    all.sort_by_key(|&identity| {
        let bits: Vec<u32> = (0..5).filter(|bit| identity & (1 << bit) != 0).collect();
        (identity.count_ones(), bits)
    });
    all
}

/// [`order`], computed once.
pub(super) static ORDER: std::sync::LazyLock<Vec<Identity>> = std::sync::LazyLock::new(order);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_round_trip_through_wubrg_letters() {
        assert_eq!(mask([]), 0);
        assert_eq!(mask(["W"]), 1);
        assert_eq!(
            mask(["G", "W"]),
            17,
            "order of the stored list is irrelevant"
        );
        assert_eq!(mask(["u", " B "]), 6, "case and padding tolerated");
        assert_eq!(mask(["X", "W"]), 1, "an unknown letter is ignored");
        assert_eq!(letters(17), ["W", "G"]);
        assert!(letters(0).is_empty());
        for identity in 0..32u8 {
            let spelled = letters(identity);
            assert_eq!(mask(spelled.iter().map(String::as_str)), identity);
        }
    }

    #[test]
    fn the_order_is_colourless_then_by_colour_count_then_wubrg() {
        let order = order();
        assert_eq!(order.len(), COUNT);
        let spelled: Vec<String> = order.iter().map(|&i| letters(i).concat()).collect();
        assert_eq!(spelled[0], "");
        assert_eq!(&spelled[1..6], ["W", "U", "B", "R", "G"]);
        assert_eq!(
            &spelled[6..16],
            ["WU", "WB", "WR", "WG", "UB", "UR", "UG", "BR", "BG", "RG"]
        );
        assert_eq!(&spelled[16..19], ["WUB", "WUR", "WUG"]);
        assert_eq!(spelled[31], "WUBRG");
        let mut unique = spelled.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), COUNT);
    }
}
