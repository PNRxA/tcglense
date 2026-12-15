//! How a bot picks: a deterministic heuristic over the card facts, not a model of real
//! drafting. A card's **value** is its rarity, a weak power proxy (EDHREC rank and price,
//! each capped so neither can dominate), and a nudge by type (creatures up, lands and
//! six-drops down, basics never). On top of that a bot **commits to colours** as it goes:
//! the two colours its picks weigh most are its lane, and the further into its pile it is the
//! more an on-colour card gains and an off-colour one loses. Ties are broken by the session's
//! seeded stream, so two bots holding the same pack can disagree, but the same draft always
//! replays the same way.

use crate::handlers::shared::rng::split_mix64;

use super::engine::DraftCard;
use super::facts::{CardFacts, FactsMap, Rarity};

/// Picks after which colour commitment stops growing.
const FULL_COMMITMENT: i32 = 12;
/// Per pick of commitment: what an on-colour card gains…
const ON_COLOUR: i32 = 10;
/// …and what each off-colour colour of a card costs it.
const OFF_COLOUR: i32 = 12;

/// A card's colour-blind value, in points. Shared with the auto-build, which ranks a
/// finished pile by the same measure.
pub fn base_value(facts: &CardFacts) -> i32 {
    if facts.is_basic_land {
        return -1_000;
    }
    let rarity = match facts.rarity {
        Rarity::Common => 100,
        Rarity::Uncommon => 180,
        Rarity::Rare => 300,
        Rarity::Mythic => 360,
        Rarity::Other => 150,
    };
    // EDHREC rank: 0..=80 points, the most-played cards highest. Unranked = nothing.
    let rank = facts.edhrec_rank.map_or(0, |rank| {
        let rank = rank.clamp(1, 30_000);
        (30_000 - rank) * 80 / 30_000
    });
    // Price: logarithmic, at most 60 points (≈ $10 and up), so a pricey card is a nudge.
    let price = facts.price_cents.map_or(0, |cents| {
        let bits = (cents.max(0) as u64 + 1).ilog2() as i32;
        (bits * 6).min(60)
    });
    let kind = if facts.is_land {
        -40
    } else if facts.is_creature {
        30
    } else {
        0
    };
    let curve = if facts.cmc >= 6 { -30 } else { 0 };
    rarity + rank + price + kind + curve
}

/// How much weight a pile puts on each colour (one per coloured card per colour).
pub fn colour_weights(picks: &[DraftCard], facts: &FactsMap) -> [i32; 5] {
    let mut weights = [0i32; 5];
    for card in picks {
        let Some(f) = facts.get(&card.id) else {
            continue;
        };
        if f.is_land {
            continue;
        }
        for (at, weight) in weights.iter_mut().enumerate() {
            if f.colors & (1 << at) != 0 {
                *weight += 1;
            }
        }
    }
    weights
}

/// The (up to) two colours a pile leans into, as a bitmask — only colours it actually holds.
pub fn lane(weights: &[i32; 5]) -> u8 {
    let mut order: Vec<usize> = (0..5).filter(|at| weights[*at] > 0).collect();
    // Heaviest first; WUBRG order breaks a tie so the lane is a pure function of the pile.
    order.sort_by(|a, b| weights[*b].cmp(&weights[*a]).then(a.cmp(b)));
    order.iter().take(2).fold(0u8, |mask, at| mask | (1 << at))
}

/// A card's score for a bot holding `picks`.
pub fn score(facts: &CardFacts, picks: &[DraftCard], all: &FactsMap) -> i32 {
    let base = base_value(facts);
    if facts.colors == 0 {
        // Colourless fits any lane.
        return base + 20;
    }
    let commitment = i32::try_from(picks.len())
        .unwrap_or(i32::MAX)
        .min(FULL_COMMITMENT);
    let lane = lane(&colour_weights(picks, all));
    let off = (facts.colors & !lane).count_ones() as i32;
    if off == 0 {
        base + commitment * ON_COLOUR
    } else {
        base - commitment * OFF_COLOUR * off
    }
}

/// The index of the card a bot at `seat` takes from `pack` at `step` of a draft seeded with
/// `seed`. `None` only for an empty pack. A card without facts (its row gone) scores as a
/// plain common.
pub fn choose(
    pack: &[DraftCard],
    picks: &[DraftCard],
    facts: &FactsMap,
    seed: u32,
    step: u32,
    seat: usize,
) -> Option<usize> {
    let mut state = (u64::from(seed) << 32) ^ (u64::from(step) << 8) ^ (seat as u64 & 0xff);
    // Warm once, as every other seeded read does, so a low seed doesn't start near zero.
    let _ = split_mix64(&mut state);
    let fallback = CardFacts::default();
    pack.iter()
        .enumerate()
        .map(|(at, card)| {
            let f = facts.get(&card.id).unwrap_or(&fallback);
            (score(f, picks, facts), split_mix64(&mut state), at)
        })
        .max_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)))
        .map(|(_, _, at)| at)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(colors: u8, rarity: Rarity) -> CardFacts {
        CardFacts {
            colors,
            rarity,
            ..CardFacts::default()
        }
    }

    fn card(id: i32) -> DraftCard {
        DraftCard { id, foil: false }
    }

    #[test]
    fn rarity_leads_an_empty_pile_and_basics_never_win() {
        let mut all = FactsMap::new();
        all.insert(1, facts(0b00001, Rarity::Common));
        all.insert(2, facts(0b00010, Rarity::Mythic));
        all.insert(
            3,
            CardFacts {
                is_basic_land: true,
                is_land: true,
                ..CardFacts::default()
            },
        );
        let pack = [card(3), card(1), card(2)];
        assert_eq!(choose(&pack, &[], &all, 1, 0, 1), Some(2));
        assert_eq!(choose(&[], &[], &all, 1, 0, 1), None);
    }

    #[test]
    fn a_committed_bot_stays_in_its_lane() {
        let mut all = FactsMap::new();
        // Twelve white picks: the lane is white.
        for id in 100..112 {
            all.insert(id, facts(0b00001, Rarity::Common));
        }
        all.insert(1, facts(0b00001, Rarity::Common));
        all.insert(2, facts(0b01000, Rarity::Rare));
        let picks: Vec<DraftCard> = (100..112).map(card).collect();
        assert_eq!(lane(&colour_weights(&picks, &all)), 0b00001);
        // An on-colour common beats an off-colour rare once committed…
        assert_eq!(choose(&[card(2), card(1)], &picks, &all, 9, 3, 2), Some(1));
        // …but not before.
        assert_eq!(choose(&[card(2), card(1)], &[], &all, 9, 3, 2), Some(0));
    }

    #[test]
    fn ties_are_broken_by_the_seeded_stream_and_replay() {
        let mut all = FactsMap::new();
        for id in 1..=8 {
            all.insert(id, facts(0b00100, Rarity::Common));
        }
        let pack: Vec<DraftCard> = (1..=8).map(card).collect();
        let first = choose(&pack, &[], &all, 42, 5, 3);
        assert_eq!(first, choose(&pack, &[], &all, 42, 5, 3));
        // Different seats, steps and seeds draw from different streams.
        let spread: std::collections::HashSet<Option<usize>> = (0..16)
            .map(|seed| choose(&pack, &[], &all, seed, 5, 3))
            .collect();
        assert!(spread.len() > 1, "{spread:?}");
    }
}
