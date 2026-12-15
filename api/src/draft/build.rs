//! The **auto-build**: a finished seat's picks as a 40-card limited deck. Pure and
//! deterministic over its inputs — but those include facts the daily sync rewrites (EDHREC
//! rank, price), so the engine runs it **once**, when the draft completes, and stores the
//! result (`engine::FrozenBuild`, read back through `Table::seat_build`). The deck a bot
//! brings to the play table, the summary the draft view shows and the deck the user can save
//! are therefore the same build every time.
//!
//! The rule is a plain one: of the ten colour pairs, take the one whose best
//! [`TARGET_SPELLS`] playables (colourless included) are worth the most by the bots' own
//! [`base_value`]; play those, and fill to forty with [`TARGET_LANDS`] basics split by the
//! coloured pips of the spells chosen. A smaller pile (a one-round draft) keeps the same
//! spell-to-land ratio rather than padding a dozen spells out with seventeen lands.
//! Everything else — off-colour cards, non-basic lands, any basic the drafter took — is
//! left over (the sideboard, in limited terms).

use super::bot::base_value;
use super::engine::DraftCard;
use super::facts::{CardFacts, FactsMap};

/// Spells in a full build.
pub const TARGET_SPELLS: usize = 23;
/// Basic lands in a full build.
pub const TARGET_LANDS: u32 = 17;
/// What a pair's unfilled spell slot costs it when choosing colours.
const MISSING_SLOT: i64 = 150;

/// A seat's auto-built deck.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AutoBuild {
    /// The colours the deck actually plays (those its basics are split over), WUBRG bitmask.
    pub colors: u8,
    /// The spells, in pick order.
    pub main: Vec<DraftCard>,
    /// Basic lands per colour, WUBRG order.
    pub basics: [u32; 5],
    /// Everything else the seat picked, in pick order.
    pub sideboard: Vec<DraftCard>,
}

impl AutoBuild {
    pub fn land_count(&self) -> u32 {
        self.basics.iter().sum()
    }
}

/// The basic land of each colour, WUBRG order.
pub const BASIC_NAMES: [&str; 5] = ["Plains", "Island", "Swamp", "Mountain", "Forest"];

/// Build a deck from `picks`.
pub fn auto_build(picks: &[DraftCard], facts: &FactsMap) -> AutoBuild {
    let fallback = CardFacts::default();
    let facts_of = |card: &DraftCard| facts.get(&card.id).unwrap_or(&fallback);

    // Spells only, ranked once: value high to low, pick order breaking a tie.
    let mut ranked: Vec<(usize, i32)> = picks
        .iter()
        .enumerate()
        .filter(|(_, card)| !facts_of(card).is_land)
        .map(|(at, card)| (at, base_value(facts_of(card))))
        .collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));

    // The best pair: the most value over its best TARGET_SPELLS playables (less a cost per
    // slot it can't fill), then the most playables, then the first pair in WUBRG order.
    let mut best: Option<(i64, usize, u8, Vec<usize>)> = None;
    for first in 0..5u8 {
        for second in first + 1..5u8 {
            let pair = (1 << first) | (1 << second);
            let chosen: Vec<usize> = ranked
                .iter()
                .filter(|(at, _)| facts_of(&picks[*at]).colors & !pair == 0)
                .take(TARGET_SPELLS)
                .map(|(at, _)| *at)
                .collect();
            // An empty slot costs a playable's worth and more: the deck would have to fill it
            // with something worse, so a deep pair beats a shallow one with one bomb.
            let missing = (TARGET_SPELLS - chosen.len()) as i64;
            let value: i64 = chosen
                .iter()
                .map(|at| i64::from(base_value(facts_of(&picks[*at]))))
                .sum::<i64>()
                - missing * MISSING_SLOT;
            let better = match &best {
                None => true,
                Some((v, n, _, _)) => (value, chosen.len()) > (*v, *n),
            };
            if better {
                best = Some((value, chosen.len(), pair, chosen));
            }
        }
    }
    let (_, _, pair, mut chosen) = best.unwrap_or_default();
    if chosen.is_empty() {
        return AutoBuild {
            sideboard: picks.to_vec(),
            ..AutoBuild::default()
        };
    }
    chosen.sort_unstable();

    // Basics: 17 for a full deck, the same ratio for a short one.
    let lands = if chosen.len() >= TARGET_SPELLS {
        TARGET_LANDS
    } else {
        ((chosen.len() as u32) * TARGET_LANDS + (TARGET_SPELLS as u32) / 2) / TARGET_SPELLS as u32
    };
    // Weigh each colour of the pair by its pips, falling back to coloured cards, then to an
    // even split (an all-colourless pile).
    let mut weights = [0u32; 5];
    for at in &chosen {
        let f = facts_of(&picks[*at]);
        for (colour, weight) in weights.iter_mut().enumerate() {
            if pair & (1 << colour) != 0 {
                *weight += u32::from(f.pips[colour]);
            }
        }
    }
    if weights.iter().all(|w| *w == 0) {
        for at in &chosen {
            let f = facts_of(&picks[*at]);
            for (colour, weight) in weights.iter_mut().enumerate() {
                if pair & f.colors & (1 << colour) != 0 {
                    *weight += 1;
                }
            }
        }
    }
    if weights.iter().all(|w| *w == 0) {
        for (colour, weight) in weights.iter_mut().enumerate() {
            if pair & (1 << colour) != 0 {
                *weight = 1;
            }
        }
    }
    let basics = split(lands, &weights);
    let colors = basics
        .iter()
        .enumerate()
        .filter(|(_, n)| **n > 0)
        .fold(0u8, |mask, (colour, _)| mask | (1 << colour));

    let mut in_main = vec![false; picks.len()];
    for at in &chosen {
        in_main[*at] = true;
    }
    let (main, sideboard): (Vec<_>, Vec<_>) =
        picks.iter().zip(in_main).partition(|(_, main)| *main);
    AutoBuild {
        colors,
        main: main.into_iter().map(|(card, _)| *card).collect(),
        basics,
        sideboard: sideboard.into_iter().map(|(card, _)| *card).collect(),
    }
}

/// Split `total` across the weighted colours by largest remainder (WUBRG order breaks a
/// tie), so the counts always sum to `total`.
fn split(total: u32, weights: &[u32; 5]) -> [u32; 5] {
    let sum: u32 = weights.iter().sum();
    let mut out = [0u32; 5];
    if sum == 0 || total == 0 {
        return out;
    }
    let mut remainders: Vec<(u32, usize)> = Vec::new();
    for (colour, weight) in weights.iter().enumerate() {
        let share = total * weight;
        out[colour] = share / sum;
        if *weight > 0 {
            remainders.push((share % sum, colour));
        }
    }
    remainders.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut left = total - out.iter().sum::<u32>();
    for (_, colour) in remainders {
        if left == 0 {
            break;
        }
        out[colour] += 1;
        left -= 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::facts::Rarity;
    use super::*;

    fn card(id: i32) -> DraftCard {
        DraftCard { id, foil: false }
    }

    fn spell(colors: u8, pips: [u8; 5], rarity: Rarity) -> CardFacts {
        CardFacts {
            colors,
            pips,
            rarity,
            ..CardFacts::default()
        }
    }

    #[test]
    fn a_full_pile_builds_forty_in_its_best_two_colours() {
        let mut facts = FactsMap::new();
        let mut picks = Vec::new();
        // 15 white, 12 blue, 5 red commons, plus a red mythic and a basic: the deep pair wins.
        for id in 0..15 {
            facts.insert(id, spell(0b00001, [1, 0, 0, 0, 0], Rarity::Common));
        }
        for id in 100..112 {
            facts.insert(id, spell(0b00010, [0, 2, 0, 0, 0], Rarity::Common));
        }
        for id in 200..205 {
            facts.insert(id, spell(0b01000, [0, 0, 0, 1, 0], Rarity::Common));
        }
        facts.insert(300, spell(0b01000, [0, 0, 0, 1, 0], Rarity::Mythic));
        facts.insert(
            400,
            CardFacts {
                is_land: true,
                is_basic_land: true,
                ..CardFacts::default()
            },
        );
        for id in facts.keys() {
            picks.push(card(*id));
        }
        picks.sort_by_key(|c| c.id);

        let build = auto_build(&picks, &facts);
        assert_eq!(build.colors, 0b00011, "white-blue");
        assert_eq!(build.main.len(), TARGET_SPELLS);
        assert_eq!(build.land_count(), TARGET_LANDS);
        assert_eq!(build.main.len() as u32 + build.land_count(), 40);
        // 15 white pips against 8×2 blue: the split follows the pips.
        assert_eq!(build.basics[0] + build.basics[1], 17);
        assert!(build.basics[2..].iter().all(|n| *n == 0));
        // Every pick lands somewhere exactly once.
        assert_eq!(build.main.len() + build.sideboard.len(), picks.len());
        assert!(build.sideboard.contains(&card(400)));
        assert!(build.sideboard.contains(&card(300)));
    }

    #[test]
    fn a_short_pile_keeps_the_ratio_and_a_mono_pile_one_colour() {
        let mut facts = FactsMap::new();
        for id in 0..10 {
            facts.insert(id, spell(0b10000, [0, 0, 0, 0, 1], Rarity::Common));
        }
        let picks: Vec<DraftCard> = (0..10).map(card).collect();
        let build = auto_build(&picks, &facts);
        assert_eq!(build.main.len(), 10);
        assert_eq!(build.land_count(), 7);
        assert_eq!(build.basics, [0, 0, 0, 0, 7]);
        assert_eq!(build.colors, 0b10000);
    }

    #[test]
    fn no_spells_builds_nothing() {
        let build = auto_build(&[card(1)], &FactsMap::new());
        // A card without facts is a colourless common spell — playable.
        assert_eq!(build.main.len(), 1);
        let mut facts = FactsMap::new();
        facts.insert(
            1,
            CardFacts {
                is_land: true,
                ..CardFacts::default()
            },
        );
        let build = auto_build(&[card(1)], &facts);
        assert!(build.main.is_empty());
        assert_eq!(build.land_count(), 0);
        assert_eq!(build.sideboard, vec![card(1)]);
    }

    #[test]
    fn the_split_sums_to_the_total() {
        assert_eq!(split(17, &[1, 1, 0, 0, 0]), [9, 8, 0, 0, 0]);
        assert_eq!(split(17, &[0, 0, 0, 0, 0]), [0; 5]);
        assert_eq!(split(5, &[3, 0, 1, 0, 0]).iter().sum::<u32>(), 5);
    }
}
