//! The combo side's pure fold, over the grouped rows `load.rs` reads from the Commander
//! Spellbook tables: combos per colour identity, per bracket tag, and the cards that are
//! pieces of the most combos. Whether there is any combo data at all is decided by the
//! loader (the shared `combo_data_available` probe), never inferred from these sums — an
//! unsynced dataset is `available: false`, not 32 zeros.

use std::cmp::Reverse;

use super::identity::{COUNT, Identity, ORDER, mask};

/// The most-combo'd cards listed; `total` stays exact.
pub(super) const TOP_CARDS: usize = 25;

/// Combos per identity, in [`ORDER`]: folded from `(stored identity, count)` groups. The
/// stored column is comma-joined WUBRG letters; two spellings of one identity (an upstream
/// order change) land in one bucket.
pub(super) fn by_identity(groups: &[(String, i64)]) -> Vec<(Identity, u32)> {
    let mut counts = [0u32; COUNT];
    for (stored, count) in groups {
        let identity = mask(stored.split(','));
        let add = u32::try_from((*count).max(0)).unwrap_or(u32::MAX);
        counts[usize::from(identity)] = counts[usize::from(identity)].saturating_add(add);
    }
    ORDER
        .iter()
        .map(|&identity| (identity, counts[usize::from(identity)]))
        .collect()
}

/// Combos per bracket tag: blank tags fold into one `None` ("untagged") bucket; most combos
/// first, ties by tag (untagged last).
pub(super) fn by_bracket(groups: &[(String, i64)]) -> Vec<(Option<String>, u32)> {
    let mut folded: Vec<(Option<String>, u32)> = Vec::new();
    for (tag, count) in groups {
        let tag = Some(tag.trim().to_string()).filter(|t| !t.is_empty());
        let add = u32::try_from((*count).max(0)).unwrap_or(u32::MAX);
        match folded.iter_mut().find(|(held, _)| *held == tag) {
            Some((_, held)) => *held = held.saturating_add(add),
            None => folded.push((tag, add)),
        }
    }
    folded.retain(|(_, count)| *count > 0);
    folded.sort_by(|(a_tag, a), (b_tag, b)| {
        b.cmp(a)
            .then_with(|| a_tag.is_none().cmp(&b_tag.is_none()))
            .then_with(|| a_tag.cmp(b_tag))
    });
    folded
}

/// One card's combo count, as grouped: `(oracle_id, name, combos)`.
pub(super) type PieceGroup = (String, String, i64);

/// The [`TOP_CARDS`] cards in the most combos: most first, ties by name, then oracle id.
pub(super) fn top_cards(mut groups: Vec<PieceGroup>) -> Vec<PieceGroup> {
    groups.retain(|(_, _, count)| *count > 0);
    groups.sort_by(|(a_oracle, a_name, a), (b_oracle, b_name, b)| {
        (Reverse(a), a_name, a_oracle).cmp(&(Reverse(b), b_name, b_oracle))
    });
    groups.truncate(TOP_CARDS);
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identities_fold_every_spelling_into_32_buckets() {
        let groups = vec![
            ("W,U".to_string(), 3),
            ("U,W".to_string(), 2),
            (String::new(), 4),
            ("W,U,B,R,G".to_string(), 1),
        ];
        let buckets = by_identity(&groups);
        assert_eq!(buckets.len(), 32);
        assert_eq!(buckets[0], (0, 4), "colourless first");
        assert!(
            buckets.contains(&(3, 5)),
            "both spellings of WU in one bucket"
        );
        assert_eq!(buckets[31], (31, 1));
        assert_eq!(buckets.iter().map(|(_, n)| n).sum::<u32>(), 10);
        assert!(by_identity(&[]).iter().all(|(_, n)| *n == 0));
    }

    #[test]
    fn brackets_fold_blank_tags_and_sort_by_count() {
        let groups = vec![
            ("R".to_string(), 2),
            (String::new(), 2),
            (" ".to_string(), 1),
            ("C".to_string(), 5),
            ("S".to_string(), 2),
            ("Z".to_string(), 0),
        ];
        assert_eq!(
            by_bracket(&groups),
            vec![
                (Some("C".to_string()), 5),
                (None, 3),
                (Some("R".to_string()), 2),
                (Some("S".to_string()), 2),
            ]
        );
    }

    #[test]
    fn top_cards_rank_by_count_then_name_and_are_capped() {
        let mut groups: Vec<PieceGroup> = (0..40)
            .map(|n| (format!("o{n:02}"), format!("Card {n:02}"), i64::from(n % 5)))
            .collect();
        groups.push(("zz".into(), "Alpha".into(), 4));
        let top = top_cards(groups);
        assert_eq!(top.len(), TOP_CARDS);
        assert_eq!(
            top[0],
            ("zz".into(), "Alpha".into(), 4),
            "a tie goes to the name"
        );
        assert_eq!(top[1].1, "Card 04");
        assert!(top.windows(2).all(|w| w[0].2 >= w[1].2));
        assert!(top.iter().all(|(_, _, n)| *n > 0), "a zero never lists");
    }
}
