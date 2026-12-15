//! How a bot picks: a deterministic heuristic over the card facts, not a model of real
//! drafting. A card's **value** is its rarity, a weak power proxy (EDHREC rank and price,
//! each capped so neither can dominate), and a nudge by type (creatures up, lands and
//! six-drops down, basics never). On top of that a bot **commits to colours** as it goes:
//! the two colours its picks weigh most are its lane, and the more coloured cards it holds in
//! that lane the more an on-colour card gains and an off-colour one loses. Commitment is the
//! lane's own weight, never the pile's length, so lands and colourless picks commit a bot to
//! nothing; a lane with an open slot (fewer than two colours) charges a colour that could fill
//! it half price, and a card sharing a colour with the lane keeps half the on-colour bonus —
//! a gold card that half fits beats one that doesn't fit at all. Ties are broken by the session's
//! seeded stream, so two bots holding the same pack can disagree, but the same draft always
//! replays the same way.

use crate::handlers::shared::rng::split_mix64;

use super::engine::DraftCard;
use super::facts::{CardFacts, FactsMap, Rarity};

/// Lane weight (coloured picks in the lane's colours) after which commitment stops growing.
const FULL_COMMITMENT: i32 = 12;
/// Per point of commitment: what an on-colour card gains…
const ON_COLOUR: i32 = 10;
/// …and what each off-colour colour of a card costs it.
const OFF_COLOUR: i32 = 12;
/// Colours in a full lane.
const LANE_COLOURS: u32 = 2;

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
    let weights = colour_weights(picks, all);
    let lane = lane(&weights);
    // How established the lane is: the weight of its own colours — so a pile of lands and
    // colourless cards (an empty lane) is committed to nothing.
    let commitment = (0..5)
        .filter(|at| lane & (1 << at) != 0)
        .map(|at| weights[at])
        .sum::<i32>()
        .min(FULL_COMMITMENT);
    let off = (facts.colors & !lane).count_ones();
    if off == 0 {
        return base + commitment * ON_COLOUR;
    }
    // Off-colour colours that would fill the lane's open slots cost half; any past them the
    // full price. A card sharing a colour with the lane keeps half the on-colour bonus.
    let open = LANE_COLOURS.saturating_sub(lane.count_ones());
    let fills = off.min(open) as i32;
    let past = off.saturating_sub(open) as i32;
    let shares = if facts.colors & lane != 0 {
        commitment * ON_COLOUR / 2
    } else {
        0
    };
    base + shares - commitment * OFF_COLOUR * past - commitment * OFF_COLOUR * fills / 2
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
        // Six white and six blue picks: the lane is white-blue.
        for id in 100..106 {
            all.insert(id, facts(0b00001, Rarity::Common));
        }
        for id in 106..112 {
            all.insert(id, facts(0b00010, Rarity::Common));
        }
        all.insert(1, facts(0b00001, Rarity::Common));
        all.insert(2, facts(0b01000, Rarity::Rare));
        let picks: Vec<DraftCard> = (100..112).map(card).collect();
        assert_eq!(lane(&colour_weights(&picks, &all)), 0b00011);
        // An on-colour common beats an off-colour rare once committed…
        assert_eq!(choose(&[card(2), card(1)], &picks, &all, 9, 3, 2), Some(1));
        // …but not before.
        assert_eq!(choose(&[card(2), card(1)], &[], &all, 9, 3, 2), Some(0));
    }

    #[test]
    fn lands_and_colourless_picks_commit_a_bot_to_nothing() {
        let mut all = FactsMap::new();
        // Six colourless picks and a land: no lane, so no colour is off-colour yet.
        for id in 100..106 {
            all.insert(id, facts(0, Rarity::Common));
        }
        all.insert(
            106,
            CardFacts {
                is_land: true,
                ..CardFacts::default()
            },
        );
        all.insert(1, facts(0, Rarity::Common));
        all.insert(2, facts(0b00010, Rarity::Uncommon));
        let picks: Vec<DraftCard> = (100..107).map(card).collect();
        assert_eq!(lane(&colour_weights(&picks, &all)), 0);
        assert_eq!(score(&all[&2], &picks, &all), base_value(&all[&2]));
        // The coloured uncommon still beats the colourless common.
        assert_eq!(choose(&[card(1), card(2)], &picks, &all, 4, 7, 1), Some(1));
    }

    #[test]
    fn an_open_lane_slot_is_cheaper_and_a_gold_card_that_half_fits_beats_one_that_doesnt() {
        let mut all = FactsMap::new();
        // Six white picks: a one-colour lane with a slot open.
        for id in 100..106 {
            all.insert(id, facts(0b00001, Rarity::Common));
        }
        all.insert(1, facts(0b00011, Rarity::Common)); // W/U
        all.insert(2, facts(0b00010, Rarity::Common)); // U
        all.insert(3, facts(0b01100, Rarity::Common)); // B/R: one fills the slot, one past it
        let picks: Vec<DraftCard> = (100..106).map(card).collect();
        let gold = score(&all[&1], &picks, &all);
        let mono = score(&all[&2], &picks, &all);
        let two_off = score(&all[&3], &picks, &all);
        assert!(gold > mono, "{gold} vs {mono}");
        assert!(mono > two_off, "{mono} vs {two_off}");
        // Half price for the open slot: 6 × 12 / 2 off a common's 100.
        assert_eq!(mono, 100 - 36);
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
