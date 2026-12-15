//! The trade matcher's **matching** — pure, no I/O: one wanter's wish-list rows against one
//! holder's collection rows, as the lines the holder could hand over.
//!
//! A line is one of the holder's printings in one finish (`regular`, or `foil` — etched
//! copies are held and valued as foil, so they are foil here too): the copies of it on offer,
//! what the holder holds of it, what the wanter wants, and the price of one copy at that
//! finish (`price_usd` / `price_usd_foil`; never the etched price, never another finish's).
//!
//! Two matching modes, the needed list's own (`decks::NeedMode`'s semantics):
//!
//! - **`card`** (the default): by gameplay identity ([`crate::handlers::decks::identity_key`]
//!   — oracle id, else name), any printing and either finish on both sides: a wish for a foil
//!   Sol Ring is met by a regular one. The copies on offer are `min(wanted, held)` over the
//!   identity, drawn from the holder's lines **the printing and finish the wanter listed
//!   first**, then the holder's **cheapest priced** copies, unpriced copies last (ties to the
//!   lower card id, regular before foil) — the copies a holder would part with first.
//! - **`printing`**: the exact printing and finish — a wished-for foil is met only by a foil
//!   of that very printing (a foil-★ variant is its own printing here).

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::handlers::decks::identity_key;

/// The finish a traded copy is held in. Etched is a price, not a holding: an etched copy is
/// held — and so traded and valued — as `foil`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "lowercase")]
pub enum TradeFinish {
    Regular,
    Foil,
}

/// How a wish list's wants meet a collection's holdings.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "lowercase")]
pub enum TradeMode {
    /// Gameplay identity (oracle id, else name): any printing and either finish meets a want.
    #[default]
    Card,
    /// The exact printing and finish.
    Printing,
}

/// One holding row (a wish-list or collection row) as the matcher reads it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Holding {
    pub card_id: i32,
    pub external_id: String,
    pub oracle_id: Option<String>,
    pub name: String,
    pub regular: i64,
    pub foil: i64,
    /// One regular copy's price in cents (`price_usd`), if priced.
    pub regular_cents: Option<i128>,
    /// One foil copy's price in cents (`price_usd_foil`), if priced.
    pub foil_cents: Option<i128>,
}

impl Holding {
    fn identity(&self) -> String {
        identity_key(self.oracle_id.as_deref(), &self.name)
    }

    fn copies(&self, finish: TradeFinish) -> i64 {
        match finish {
            TradeFinish::Regular => self.regular,
            TradeFinish::Foil => self.foil,
        }
        .max(0)
    }

    fn cents(&self, finish: TradeFinish) -> Option<i128> {
        match finish {
            TradeFinish::Regular => self.regular_cents,
            TradeFinish::Foil => self.foil_cents,
        }
    }
}

/// One line the holder could hand over.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Line {
    /// Index into the `haves` slice the line came from.
    pub have: usize,
    pub finish: TradeFinish,
    /// Copies on offer from this line (always ≥ 1).
    pub quantity: i64,
    /// Copies of this printing in this finish the holder holds.
    pub held: i64,
    /// Copies the wanter wants of the match key: the whole identity (any printing and finish)
    /// in `card` mode, this printing in this finish in `printing` mode.
    pub wanted: i64,
    /// One copy's price at this finish, in cents.
    pub unit_cents: Option<i128>,
}

const FINISHES: [TradeFinish; 2] = [TradeFinish::Regular, TradeFinish::Foil];

/// The lines `haves` can offer against `wants`, sorted by card name, then external id, then
/// finish (regular first).
pub(crate) fn match_lines(wants: &[Holding], haves: &[Holding], matching: TradeMode) -> Vec<Line> {
    // What the wanter wants, per (printing, finish) and per identity.
    let mut wanted_exact: HashMap<(i32, TradeFinish), i64> = HashMap::new();
    let mut wanted_identity: HashMap<String, i64> = HashMap::new();
    for want in wants {
        for finish in FINISHES {
            let copies = want.copies(finish);
            if copies > 0 {
                *wanted_exact.entry((want.card_id, finish)).or_default() += copies;
                *wanted_identity.entry(want.identity()).or_default() += copies;
            }
        }
    }

    let mut lines = match matching {
        TradeMode::Printing => haves
            .iter()
            .enumerate()
            .flat_map(|(have, holding)| FINISHES.map(|finish| (have, holding, finish)))
            .filter_map(|(have, holding, finish)| {
                let held = holding.copies(finish);
                let wanted = wanted_exact
                    .get(&(holding.card_id, finish))
                    .copied()
                    .unwrap_or(0);
                let quantity = held.min(wanted);
                (quantity > 0).then(|| Line {
                    have,
                    finish,
                    quantity,
                    held,
                    wanted,
                    unit_cents: holding.cents(finish),
                })
            })
            .collect(),
        TradeMode::Card => card_lines(haves, &wanted_exact, &wanted_identity),
    };
    lines.sort_by(|a, b| {
        let (ha, hb) = (&haves[a.have], &haves[b.have]);
        ha.name
            .cmp(&hb.name)
            .then_with(|| ha.external_id.cmp(&hb.external_id))
            .then(a.finish.cmp(&b.finish))
    });
    lines
}

/// `card` mode: per identity, `min(wanted, held)` copies allocated over the holder's lines —
/// exact matches first, then cheapest priced, unpriced last.
fn card_lines(
    haves: &[Holding],
    wanted_exact: &HashMap<(i32, TradeFinish), i64>,
    wanted_identity: &HashMap<String, i64>,
) -> Vec<Line> {
    // The holder's lines per wanted identity.
    let mut groups: HashMap<String, Vec<Line>> = HashMap::new();
    for (have, holding) in haves.iter().enumerate() {
        let identity = holding.identity();
        let Some(&wanted) = wanted_identity.get(&identity) else {
            continue;
        };
        for finish in FINISHES {
            let held = holding.copies(finish);
            if held > 0 {
                groups.entry(identity.clone()).or_default().push(Line {
                    have,
                    finish,
                    quantity: 0,
                    held,
                    wanted,
                    unit_cents: holding.cents(finish),
                });
            }
        }
    }

    let mut out = Vec::new();
    for (_, mut lines) in groups {
        let wanted = lines.first().map_or(0, |line| line.wanted);
        let held: i64 = lines.iter().map(|line| line.held).sum();
        let mut left = wanted.min(held);
        // Exact matches first: the printing and finish the wanter listed. Their sum never
        // exceeds `wanted` (each is capped by a distinct key's wanted copies) nor `held`.
        for line in &mut lines {
            let exact = wanted_exact
                .get(&(haves[line.have].card_id, line.finish))
                .copied()
                .unwrap_or(0);
            let take = line.held.min(exact).min(left);
            line.quantity = take;
            left -= take;
        }
        // Then the holder's cheapest priced copies, unpriced last.
        lines.sort_by(|a, b| {
            let price = |line: &Line| (line.unit_cents.is_none(), line.unit_cents);
            price(a)
                .cmp(&price(b))
                .then_with(|| haves[a.have].card_id.cmp(&haves[b.have].card_id))
                .then(a.finish.cmp(&b.finish))
        });
        for line in &mut lines {
            let take = (line.held - line.quantity).min(left);
            line.quantity += take;
            left -= take;
        }
        out.extend(lines.into_iter().filter(|line| line.quantity > 0));
    }
    out
}

/// What makes a `receive` line and a `give` line the same thing changing hands, per mode: the
/// mode's own notion of "the same card". Under `card`, any printing and finish of one gameplay
/// identity is one card, so swapping two printings (or a regular for a foil) of it is a no-op
/// by that mode's definition. Under `printing`, the exact printing **and finish** — a regular
/// for the foil of the same printing is a real trade; the same printing in the same finish
/// both ways is not.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum SwapKey {
    Card(String),
    Printing(i32, TradeFinish),
}

fn swap_key(line: &Line, haves: &[Holding], mode: TradeMode) -> SwapKey {
    let holding = &haves[line.have];
    match mode {
        TradeMode::Card => SwapKey::Card(holding.identity()),
        TradeMode::Printing => SwapKey::Printing(holding.card_id, line.finish),
    }
}

/// Which lines may enter the suggestion: a line whose [`SwapKey`] appears on **both** sides
/// (we both want it and both hold it) never does — picking it both ways is a net-zero swap
/// that only inflates the value traded. The match lists still show those lines; only the
/// suggestion's candidates leave them out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SuggestionEligibility {
    /// Per `receive` line, whether it may be suggested.
    pub receive: Vec<bool>,
    /// Per `give` line, whether it may be suggested.
    pub give: Vec<bool>,
    /// Distinct keys found on both sides (the cards left out).
    pub both_ways: usize,
}

/// [`SuggestionEligibility`] for one trade: `receive` lines index `their_haves`, `give` lines
/// index `my_haves`.
pub(crate) fn suggestion_eligibility(
    receive: &[Line],
    their_haves: &[Holding],
    give: &[Line],
    my_haves: &[Holding],
    mode: TradeMode,
) -> SuggestionEligibility {
    let receive_keys: Vec<SwapKey> = receive
        .iter()
        .map(|line| swap_key(line, their_haves, mode))
        .collect();
    let give_keys: Vec<SwapKey> = give
        .iter()
        .map(|line| swap_key(line, my_haves, mode))
        .collect();
    let on_receive: HashSet<&SwapKey> = receive_keys.iter().collect();
    let both: HashSet<&SwapKey> = give_keys
        .iter()
        .filter(|key| on_receive.contains(key))
        .collect();
    SuggestionEligibility {
        receive: receive_keys.iter().map(|k| !both.contains(k)).collect(),
        give: give_keys.iter().map(|k| !both.contains(k)).collect(),
        both_ways: both.len(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn holding(card_id: i32, oracle: Option<&str>, regular: i64, foil: i64) -> Holding {
        Holding {
            card_id,
            external_id: format!("ext-{card_id}"),
            oracle_id: oracle.map(str::to_string),
            name: format!("Card {}", oracle.unwrap_or("none")),
            regular,
            foil,
            regular_cents: Some(i128::from(card_id) * 100),
            foil_cents: Some(i128::from(card_id) * 300),
        }
    }

    /// `(card id, finish, quantity, held, wanted)` per line.
    fn summary(lines: &[Line], haves: &[Holding]) -> Vec<(i32, TradeFinish, i64, i64, i64)> {
        lines
            .iter()
            .map(|l| {
                (
                    haves[l.have].card_id,
                    l.finish,
                    l.quantity,
                    l.held,
                    l.wanted,
                )
            })
            .collect()
    }

    #[test]
    fn printing_mode_matches_the_exact_printing_and_finish() {
        let wants = [holding(1, Some("a"), 2, 1), holding(2, Some("b"), 0, 1)];
        let haves = [
            holding(1, Some("a"), 5, 0), // regular met (2 of 5); the foil isn't held
            holding(2, Some("b"), 3, 0), // a regular isn't the wanted foil
            holding(3, Some("a"), 4, 4), // another printing of `a`: not this mode's match
        ];
        let lines = match_lines(&wants, &haves, TradeMode::Printing);
        assert_eq!(
            summary(&lines, &haves),
            [(1, TradeFinish::Regular, 2, 5, 2)]
        );
        assert_eq!(lines[0].unit_cents, Some(100));
    }

    #[test]
    fn card_mode_takes_any_printing_and_finish_exact_first_then_cheapest() {
        // Wants 3 copies of `a`: 1 foil of printing 5 and 2 regular of printing 9.
        let wants = [holding(5, Some("a"), 0, 1), holding(9, Some("a"), 2, 0)];
        // The holder: printing 5 foil ×1 (exact), printing 7 regular ×2 ($7), printing 2
        // regular ×1 ($2), printing 2 foil ×1 ($6).
        let haves = [
            holding(5, Some("a"), 0, 1),
            holding(7, Some("a"), 2, 0),
            holding(2, Some("a"), 1, 1),
        ];
        let lines = match_lines(&wants, &haves, TradeMode::Card);
        let mut got = summary(&lines, &haves);
        got.sort_by_key(|l| (l.0, l.1));
        // Exact foil of 5 first (1), then the cheapest: printing 2's regular at $2.00 (1),
        // then printing 2's foil at $6.00 (1) — never printing 7's $7.00.
        assert_eq!(
            got,
            [
                (2, TradeFinish::Regular, 1, 1, 3),
                (2, TradeFinish::Foil, 1, 1, 3),
                (5, TradeFinish::Foil, 1, 1, 3),
            ]
        );
        let offered: i64 = lines.iter().map(|l| l.quantity).sum();
        assert_eq!(offered, 3, "min(wanted 3, held 5)");
    }

    #[test]
    fn card_mode_offers_unpriced_copies_last_and_caps_at_what_is_held() {
        let wants = [holding(1, Some("a"), 10, 0)];
        let mut unpriced = holding(2, Some("a"), 1, 0);
        unpriced.regular_cents = None;
        let haves = [unpriced, holding(3, Some("a"), 2, 0)];
        let lines = match_lines(&wants, &haves, TradeMode::Card);
        let mut got = summary(&lines, &haves);
        got.sort_by_key(|l| l.0);
        assert_eq!(
            got,
            [
                (2, TradeFinish::Regular, 1, 1, 10),
                (3, TradeFinish::Regular, 2, 2, 10)
            ]
        );
        // Wanting one: the priced copy goes before the unpriced one.
        let wants = [holding(1, Some("a"), 1, 0)];
        let lines = match_lines(&wants, &haves, TradeMode::Card);
        assert_eq!(
            summary(&lines, &haves),
            [(3, TradeFinish::Regular, 1, 2, 1)]
        );
    }

    #[test]
    fn identity_falls_back_to_the_name_and_unwanted_cards_never_match() {
        let wants = [holding(1, None, 1, 0)];
        let haves = [
            holding(2, None, 1, 0),      // same name ("Card none"): a match
            holding(3, Some("z"), 1, 0), // another card
        ];
        let lines = match_lines(&wants, &haves, TradeMode::Card);
        assert_eq!(
            summary(&lines, &haves),
            [(2, TradeFinish::Regular, 1, 1, 1)]
        );
        assert!(match_lines(&[], &haves, TradeMode::Card).is_empty());
        assert!(match_lines(&wants, &[], TradeMode::Printing).is_empty());
    }

    #[test]
    fn a_card_matching_both_ways_is_never_suggestion_eligible_in_card_mode() {
        // Both of us want and hold `a` (different printings and finishes — still one card in
        // this mode); only I want `b` (they hold it), only they want `c` (I hold it).
        let my_wants = [holding(1, Some("a"), 1, 0), holding(2, Some("b"), 1, 0)];
        let their_haves = [holding(3, Some("a"), 0, 2), holding(2, Some("b"), 1, 0)];
        let their_wants = [holding(1, Some("a"), 1, 0), holding(4, Some("c"), 1, 0)];
        let my_haves = [holding(1, Some("a"), 1, 0), holding(4, Some("c"), 1, 0)];
        let receive = match_lines(&my_wants, &their_haves, TradeMode::Card);
        let give = match_lines(&their_wants, &my_haves, TradeMode::Card);
        let e = suggestion_eligibility(&receive, &their_haves, &give, &my_haves, TradeMode::Card);
        let eligible = |lines: &[Line], haves: &[Holding], mask: &[bool]| -> Vec<i32> {
            lines
                .iter()
                .zip(mask)
                .filter(|(_, ok)| **ok)
                .map(|(l, _)| haves[l.have].card_id)
                .collect()
        };
        assert_eq!(e.both_ways, 1);
        assert_eq!(eligible(&receive, &their_haves, &e.receive), [2]);
        assert_eq!(eligible(&give, &my_haves, &e.give), [4]);
        // The match lists themselves keep `a` both ways.
        assert_eq!(receive.len(), 2);
        assert_eq!(give.len(), 2);
    }

    #[test]
    fn printing_mode_excludes_only_the_same_printing_and_finish_both_ways() {
        // Printing 1: I want its regular, they hold it; they want its regular, I hold it — a
        // no-op swap. Printing 2: I want its foil, they want its regular — a real trade.
        let my_wants = [holding(1, Some("a"), 1, 0), holding(2, Some("b"), 0, 1)];
        let their_haves = [holding(1, Some("a"), 1, 0), holding(2, Some("b"), 0, 1)];
        let their_wants = [holding(1, Some("a"), 1, 0), holding(2, Some("b"), 1, 0)];
        let my_haves = [holding(1, Some("a"), 1, 0), holding(2, Some("b"), 1, 0)];
        let receive = match_lines(&my_wants, &their_haves, TradeMode::Printing);
        let give = match_lines(&their_wants, &my_haves, TradeMode::Printing);
        let e = suggestion_eligibility(
            &receive,
            &their_haves,
            &give,
            &my_haves,
            TradeMode::Printing,
        );
        assert_eq!(e.both_ways, 1);
        let keyed = |lines: &[Line], haves: &[Holding], mask: &[bool]| {
            lines
                .iter()
                .zip(mask)
                .map(|(l, ok)| (haves[l.have].card_id, l.finish, *ok))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            keyed(&receive, &their_haves, &e.receive),
            [
                (1, TradeFinish::Regular, false),
                (2, TradeFinish::Foil, true)
            ]
        );
        assert_eq!(
            keyed(&give, &my_haves, &e.give),
            [
                (1, TradeFinish::Regular, false),
                (2, TradeFinish::Regular, true)
            ]
        );
        // Nothing both ways: everything eligible.
        let e = suggestion_eligibility(&receive, &their_haves, &[], &my_haves, TradeMode::Card);
        assert_eq!(
            (e.both_ways, e.receive, e.give),
            (0, vec![true, true], vec![])
        );
    }
}
