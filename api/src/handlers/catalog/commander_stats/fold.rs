//! The commander side's pure fold: from the scanned printings ([`Printing`], one per
//! `catalog_cards` row the bounded prefilter let through, already judged by the deck rules'
//! eligibility predicate) to one entry per **card** — folded by gameplay identity
//! ([`crate::handlers::decks::identity_key`]: `oracle_id`, else the name) — and from those to
//! the 32 identity buckets, the by-year growth and the popular commanders.
//!
//! No database and no clock here: everything is a function of the rows, unit-tested below.

use std::collections::HashMap;

use crate::handlers::decks::LegalityStatus;

use super::identity::{COUNT, Identity, ORDER};

/// Popular commanders named per identity; `unranked` and `count` stay exact.
pub(super) const POPULAR_PER_IDENTITY: usize = 5;

/// One scanned printing, cut to what the fold reads (the wide catalog row is dropped as the
/// page is read).
#[derive(Debug, Clone)]
pub(super) struct Printing {
    /// The gameplay identity the fold keys on (`o:<oracle_id>`, else `n:<name>`).
    pub key: String,
    pub external_id: String,
    pub name: String,
    /// A `reversible_card` printing (`X // X`): never chosen to represent its card while
    /// another printing exists, so the card reads under its own name.
    pub reversible: bool,
    /// The printing's release date, else its set's (`YYYY-MM-DD`); `None` when neither is
    /// known.
    pub released: Option<String>,
    /// The deck rules' verdict: may this printing lead a Commander deck.
    pub eligible: bool,
    /// Its `commander` legality, `None` when the row carries no such datum.
    pub legality: Option<LegalityStatus>,
    pub identity: Identity,
    pub edhrec_rank: Option<i32>,
}

/// A card's standing in the Commander format, folded over its printings: the most permissive
/// status any printing states wins (they agree in practice — the provider's legality is per
/// card).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Standing {
    /// No printing carries a `commander` legality datum.
    Unknown,
    /// `not_legal` (a token, an Alchemy rebalance, an Un-card, an art card, …).
    NotLegal,
    Banned,
    /// `legal` (or `restricted`, which Commander never uses but would still be playable).
    Legal,
}

impl Standing {
    fn of(status: Option<LegalityStatus>) -> Self {
        match status {
            None => Self::Unknown,
            Some(LegalityStatus::NotLegal) => Self::NotLegal,
            Some(LegalityStatus::Banned) => Self::Banned,
            Some(LegalityStatus::Legal | LegalityStatus::Restricted) => Self::Legal,
        }
    }
}

/// One commander-eligible card, folded over its scanned printings.
#[derive(Debug, Clone)]
pub(super) struct Commander {
    pub key: String,
    /// The representative printing: not reversible when another printing is, then the newest
    /// release, then the smallest external id — so the answer is stable.
    pub card_id: String,
    pub name: String,
    pub identity: Identity,
    pub standing: Standing,
    /// The year of its first (earliest dated) printing.
    pub first_year: Option<i32>,
    /// The best (lowest) EDHREC rank any printing carries.
    pub edhrec_rank: Option<i32>,
}

/// `2024` from `2024-06-20`; `None` for a missing or malformed date.
pub(super) fn year_of(date: Option<&str>) -> Option<i32> {
    let year = date?.get(..4)?;
    year.bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| year.parse().ok())
        .flatten()
}

/// Whether `candidate` should represent its card instead of `held`.
fn represents_better(candidate: &Printing, held: &Printing) -> bool {
    let rank = |p: &Printing| (p.reversible, std::cmp::Reverse(p.released.clone()));
    match rank(candidate).cmp(&rank(held)) {
        std::cmp::Ordering::Less => true,
        std::cmp::Ordering::Greater => false,
        std::cmp::Ordering::Equal => candidate.external_id < held.external_id,
    }
}

/// Fold printings into cards. A card is a commander when **any** of its printings is
/// eligible (they share a type line and rules text; a reversible printing reads its first
/// face's); every printing of it then counts towards its first year, identity and rank.
/// Cards no printing makes eligible are dropped. Sorted by key, so the result is stable.
pub(super) fn fold_commanders(printings: Vec<Printing>) -> Vec<Commander> {
    let mut groups: HashMap<String, Vec<Printing>> = HashMap::new();
    for printing in printings {
        groups
            .entry(printing.key.clone())
            .or_default()
            .push(printing);
    }
    let mut commanders: Vec<Commander> = groups
        .into_iter()
        .filter(|(_, printings)| printings.iter().any(|p| p.eligible))
        .filter_map(|(key, printings)| {
            let mut best = printings.first()?;
            for printing in &printings[1..] {
                if represents_better(printing, best) {
                    best = printing;
                }
            }
            Some(Commander {
                card_id: best.external_id.clone(),
                name: best.name.clone(),
                identity: printings.iter().fold(0, |mask, p| mask | p.identity),
                standing: printings
                    .iter()
                    .map(|p| Standing::of(p.legality))
                    .max()
                    .unwrap_or(Standing::Unknown),
                first_year: printings
                    .iter()
                    .filter_map(|p| year_of(p.released.as_deref()))
                    .min(),
                edhrec_rank: printings.iter().filter_map(|p| p.edhrec_rank).min(),
                key,
            })
        })
        .collect();
    commanders.sort_by(|a, b| a.key.cmp(&b.key));
    commanders
}

/// Game Changers listed; `total` stays exact.
pub(super) const GAME_CHANGER_CAP: usize = 200;

/// One Game Changer, folded over its flagged printings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct GameChanger {
    pub card_id: String,
    pub name: String,
    pub identity: Identity,
    /// Whether any printing may lead a Commander deck.
    pub can_lead: bool,
}

/// Fold the flagged printings into cards (the same identity key and representative rule as
/// the commanders), by name then key; returns the exact count and the capped list.
pub(super) fn fold_game_changers(printings: Vec<Printing>) -> (u32, Vec<GameChanger>) {
    let mut groups: HashMap<String, Vec<Printing>> = HashMap::new();
    for printing in printings {
        groups
            .entry(printing.key.clone())
            .or_default()
            .push(printing);
    }
    let mut cards: Vec<(String, GameChanger)> = groups
        .into_iter()
        .filter_map(|(key, printings)| {
            let mut best = printings.first()?;
            for printing in &printings[1..] {
                if represents_better(printing, best) {
                    best = printing;
                }
            }
            Some((
                key,
                GameChanger {
                    card_id: best.external_id.clone(),
                    name: best.name.clone(),
                    identity: printings.iter().fold(0, |mask, p| mask | p.identity),
                    can_lead: printings.iter().any(|p| p.eligible),
                },
            ))
        })
        .collect();
    cards.sort_by(|(a_key, a), (b_key, b)| a.name.cmp(&b.name).then_with(|| a_key.cmp(b_key)));
    let total = cards.len() as u32;
    (
        total,
        cards
            .into_iter()
            .take(GAME_CHANGER_CAP)
            .map(|(_, card)| card)
            .collect(),
    )
}

/// One identity's commanders.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Bucket {
    /// Commander-legal commanders.
    pub count: u32,
    /// Eligible by the rules but banned in Commander.
    pub banned: u32,
    /// New legal commanders per year, aligned with [`Landscape::years`].
    pub by_year: Vec<u32>,
    /// Legal commanders with no known first-printing date.
    pub undated: u32,
    /// The most popular legal commanders by EDHREC rank, best first, at most
    /// [`POPULAR_PER_IDENTITY`].
    pub popular: Vec<Popular>,
    /// Legal commanders carrying no EDHREC rank (never listed in `popular`).
    pub unranked: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Popular {
    pub card_id: String,
    pub name: String,
    pub edhrec_rank: i32,
}

/// The commander side, bucketed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Landscape {
    pub total: u32,
    pub banned: u32,
    pub not_legal: u32,
    pub unknown_legality: u32,
    pub undated: u32,
    /// Every year from the first legal commander's to the last's, contiguous (empty when
    /// none is dated).
    pub years: Vec<i32>,
    /// One per identity, in [`ORDER`].
    pub buckets: Vec<(Identity, Bucket)>,
}

/// Bucket the folded commanders by identity: the legal ones counted, by first year and in
/// the popularity lists; banned ones counted apart; not-legal and unknown-legality ones only
/// in their totals (never in a bucket — "can be a commander in a Commander game" needs the
/// format to allow the card).
pub(super) fn bucket(commanders: &[Commander]) -> Landscape {
    let legal: Vec<&Commander> = commanders
        .iter()
        .filter(|c| c.standing == Standing::Legal)
        .collect();
    let count_of = |standing| commanders.iter().filter(|c| c.standing == standing).count() as u32;
    let first = legal.iter().filter_map(|c| c.first_year).min();
    let last = legal.iter().filter_map(|c| c.first_year).max();
    let years: Vec<i32> = match (first, last) {
        (Some(first), Some(last)) => (first..=last).collect(),
        _ => Vec::new(),
    };

    let mut buckets: Vec<Bucket> = vec![
        Bucket {
            by_year: vec![0; years.len()],
            ..Bucket::default()
        };
        COUNT
    ];
    let mut ranked: Vec<Vec<&Commander>> = vec![Vec::new(); COUNT];
    for commander in commanders {
        let bucket = &mut buckets[usize::from(commander.identity) % COUNT];
        match commander.standing {
            Standing::Banned => bucket.banned += 1,
            Standing::Legal => {
                bucket.count += 1;
                match commander.first_year.zip(first) {
                    Some((year, first)) => bucket.by_year[(year - first) as usize] += 1,
                    None => bucket.undated += 1,
                }
                match commander.edhrec_rank {
                    Some(_) => ranked[usize::from(commander.identity) % COUNT].push(commander),
                    None => bucket.unranked += 1,
                }
            }
            Standing::NotLegal | Standing::Unknown => {}
        }
    }
    for (bucket, mut ranked) in buckets.iter_mut().zip(ranked) {
        // Best rank first; a tie (EDHREC ranks are unique, but two printings' ranks could be
        // stale differently) by name, then identity key — stable.
        ranked.sort_by(|a, b| {
            a.edhrec_rank
                .cmp(&b.edhrec_rank)
                .then_with(|| a.name.cmp(&b.name))
                .then_with(|| a.key.cmp(&b.key))
        });
        bucket.popular = ranked
            .into_iter()
            .take(POPULAR_PER_IDENTITY)
            .filter_map(|c| {
                Some(Popular {
                    card_id: c.card_id.clone(),
                    name: c.name.clone(),
                    edhrec_rank: c.edhrec_rank?,
                })
            })
            .collect();
    }

    Landscape {
        total: legal.len() as u32,
        banned: count_of(Standing::Banned),
        not_legal: count_of(Standing::NotLegal),
        unknown_legality: count_of(Standing::Unknown),
        undated: buckets.iter().map(|b| b.undated).sum(),
        years,
        buckets: ORDER
            .iter()
            .map(|&identity| (identity, buckets[usize::from(identity)].clone()))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn printing(key: &str, id: &str, released: Option<&str>) -> Printing {
        Printing {
            key: key.into(),
            external_id: id.into(),
            name: format!("Card {key}"),
            reversible: false,
            released: released.map(str::to_string),
            eligible: true,
            legality: Some(LegalityStatus::Legal),
            identity: 1,
            edhrec_rank: None,
        }
    }

    #[test]
    fn year_of_reads_the_leading_year_only() {
        assert_eq!(year_of(Some("2024-06-20")), Some(2024));
        assert_eq!(year_of(Some("1993")), Some(1993));
        assert_eq!(year_of(Some("19x3-01-01")), None);
        assert_eq!(year_of(Some("")), None);
        assert_eq!(year_of(None), None);
    }

    #[test]
    fn printings_fold_to_one_card_per_identity() {
        let mut reprint = printing("o:a", "a-2", Some("2020-01-01"));
        reprint.edhrec_rank = Some(30);
        let mut first = printing("o:a", "a-1", Some("2011-05-01"));
        first.edhrec_rank = Some(40);
        // A reversible printing is newest but never represents the card.
        let mut reversible = printing("o:a", "a-3", Some("2023-01-01"));
        reversible.reversible = true;
        reversible.name = "Card o:a // Card o:a".into();
        let folded = fold_commanders(vec![reprint, reversible, first]);
        assert_eq!(folded.len(), 1, "three printings, one card");
        let card = &folded[0];
        assert_eq!(card.card_id, "a-2", "the newest non-reversible printing");
        assert_eq!(card.name, "Card o:a");
        assert_eq!(card.first_year, Some(2011), "the earliest printing's year");
        assert_eq!(card.edhrec_rank, Some(30), "the best rank");
    }

    #[test]
    fn a_card_is_a_commander_when_any_printing_may_lead() {
        let mut never = printing("o:b", "b-1", None);
        never.eligible = false;
        let mut mixed = printing("o:c", "c-1", None);
        mixed.eligible = false;
        let mixed_ok = printing("o:c", "c-2", None);
        let folded = fold_commanders(vec![never, mixed, mixed_ok]);
        assert_eq!(
            folded.iter().map(|c| c.key.as_str()).collect::<Vec<_>>(),
            ["o:c"]
        );
    }

    #[test]
    fn ties_pick_the_smallest_external_id_and_the_most_permissive_standing() {
        let mut a = printing("n:X", "z", Some("2020-01-01"));
        a.legality = Some(LegalityStatus::Banned);
        let mut b = printing("n:X", "m", Some("2020-01-01"));
        b.legality = None;
        b.identity = 2;
        let folded = fold_commanders(vec![a, b]);
        assert_eq!(folded[0].card_id, "m");
        assert_eq!(folded[0].standing, Standing::Banned);
        assert_eq!(
            folded[0].identity, 3,
            "identity is the union over printings"
        );
    }

    fn commander(key: &str, identity: Identity, year: Option<i32>, rank: Option<i32>) -> Commander {
        Commander {
            key: key.into(),
            card_id: format!("id-{key}"),
            name: format!("Name {key}"),
            identity,
            standing: Standing::Legal,
            first_year: year,
            edhrec_rank: rank,
        }
    }

    #[test]
    fn buckets_count_legal_commanders_by_identity_and_first_year() {
        let mut banned = commander("x", 1, Some(2001), Some(1));
        banned.standing = Standing::Banned;
        let mut token = commander("t", 1, Some(2001), None);
        token.standing = Standing::NotLegal;
        let mut unknown = commander("u", 0, None, None);
        unknown.standing = Standing::Unknown;
        let landscape = bucket(&[
            commander("a", 1, Some(1994), Some(500)),
            commander("b", 1, Some(1996), None),
            commander("c", 1, None, Some(20)),
            commander("d", 3, Some(1996), Some(7)),
            commander("e", 0, Some(1995), None),
            banned,
            token,
            unknown,
        ]);
        assert_eq!(landscape.total, 5);
        assert_eq!(landscape.banned, 1);
        assert_eq!(landscape.not_legal, 1);
        assert_eq!(landscape.unknown_legality, 1);
        assert_eq!(landscape.undated, 1);
        assert_eq!(
            landscape.years,
            [1994, 1995, 1996],
            "from the first to the last legal commander's year, banned ones aside"
        );
        assert_eq!(landscape.buckets.len(), 32);
        let find = |identity: Identity| {
            landscape
                .buckets
                .iter()
                .find(|(i, _)| *i == identity)
                .map(|(_, b)| b.clone())
                .unwrap()
        };
        let white = find(1);
        assert_eq!(white.count, 3);
        assert_eq!(white.banned, 1);
        assert_eq!(white.by_year, [1, 0, 1]);
        assert_eq!(white.undated, 1);
        assert_eq!(white.unranked, 1);
        assert_eq!(
            white
                .popular
                .iter()
                .map(|p| (p.name.as_str(), p.edhrec_rank))
                .collect::<Vec<_>>(),
            [("Name c", 20), ("Name a", 500)],
            "best rank first; the banned card never listed"
        );
        let colourless = find(0);
        assert_eq!(colourless.count, 1);
        assert_eq!(colourless.by_year, [0, 1, 0]);
        assert_eq!(find(3).count, 1);
        assert_eq!(
            find(31),
            Bucket {
                by_year: vec![0; 3],
                ..Bucket::default()
            }
        );
        // Every bucket's years sum with its undated to its count.
        for (_, b) in &landscape.buckets {
            assert_eq!(b.by_year.iter().sum::<u32>() + b.undated, b.count);
        }
    }

    #[test]
    fn popular_lists_are_capped_and_tie_broken_by_name() {
        let commanders: Vec<Commander> = (0..9)
            .map(|n| {
                commander(
                    &format!("k{n}"),
                    4,
                    Some(2020),
                    Some(if n < 2 { 5 } else { 10 + n }),
                )
            })
            .collect();
        let landscape = bucket(&commanders);
        let black = &landscape.buckets.iter().find(|(i, _)| *i == 4).unwrap().1;
        assert_eq!(black.popular.len(), POPULAR_PER_IDENTITY);
        assert_eq!(black.count, 9, "the count stays exact");
        assert_eq!(black.popular[0].name, "Name k0");
        assert_eq!(black.popular[1].name, "Name k1");
        assert_eq!(black.popular[2].edhrec_rank, 12);
    }

    #[test]
    fn game_changers_fold_by_identity_sort_by_name_and_cap() {
        let mut lead = printing("o:z", "z-1", Some("2010-01-01"));
        lead.name = "Zur".into();
        let mut also = printing("o:z", "z-2", Some("2021-01-01"));
        also.name = "Zur".into();
        also.eligible = false;
        let mut rock = printing("o:r", "r-1", None);
        rock.name = "Mana Rock".into();
        rock.eligible = false;
        rock.identity = 0;
        let (total, cards) = fold_game_changers(vec![lead, also, rock]);
        assert_eq!(total, 2);
        assert_eq!(
            cards,
            vec![
                GameChanger {
                    card_id: "r-1".into(),
                    name: "Mana Rock".into(),
                    identity: 0,
                    can_lead: false,
                },
                GameChanger {
                    card_id: "z-2".into(),
                    name: "Zur".into(),
                    identity: 1,
                    can_lead: true,
                },
            ]
        );
        let many: Vec<Printing> = (0..GAME_CHANGER_CAP + 5)
            .map(|n| printing(&format!("o:{n:04}"), &format!("{n}"), None))
            .collect();
        let (total, cards) = fold_game_changers(many);
        assert_eq!(
            total as usize,
            GAME_CHANGER_CAP + 5,
            "the total stays exact"
        );
        assert_eq!(cards.len(), GAME_CHANGER_CAP);
    }

    #[test]
    fn nothing_dated_means_no_year_axis() {
        let landscape = bucket(&[commander("a", 1, None, None)]);
        assert!(landscape.years.is_empty());
        assert_eq!(landscape.undated, 1);
        assert!(landscape.buckets.iter().all(|(_, b)| b.by_year.is_empty()));
        assert_eq!(
            bucket(&[]),
            Landscape {
                buckets: ORDER.iter().map(|&i| (i, Bucket::default())).collect(),
                ..Landscape::default()
            }
        );
    }
}
