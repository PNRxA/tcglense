//! The shopping list's pure pieces: the demand bookkeeping a group of deck rows folds into,
//! the shortfall rule each [`NeedDemand`] states, the held-price average, and the totals —
//! no I/O, so every rule is unit-tested here rather than through a database.

use std::collections::{BTreeMap, HashMap};

use crate::entities::card;
use crate::handlers::shared::valuation::{format_cents, price_cents};

use super::super::{NeedDemand, NeededCard, NeededTotals};

/// Copies wanted of one printing, by finish.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Demand {
    pub regular: i64,
    pub foil: i64,
}

impl Demand {
    pub fn copies(self) -> i64 {
        self.regular + self.foil
    }

    pub fn add(&mut self, other: Demand) {
        self.regular += other.regular;
        self.foil += other.foil;
    }
}

/// One printing a demand group draws on: its catalog row, and the copies wanted of it by
/// every deck and by the scoped deck alone.
pub(super) struct PrintingDemand {
    pub card: card::Model,
    pub all: Demand,
    pub scoped: Demand,
}

impl PrintingDemand {
    pub fn new(card: card::Model) -> Self {
        Self {
            card,
            all: Demand::default(),
            scoped: Demand::default(),
        }
    }
}

/// One demand group — a gameplay identity in `card` mode, a printing in `printing` mode.
#[derive(Default)]
pub(super) struct Group {
    /// Copies wanted by every deck.
    pub required: i64,
    /// Copies wanted by the scoped deck (zero without a scope).
    pub scoped_required: i64,
    /// Deck id -> the copies that deck wants of this group (every section outside a
    /// maybeboard, every printing, both finishes). Its keys are the wanting decks; its
    /// largest value is the hungriest deck's demand, which [`NeedDemand::Max`] reads.
    pub per_deck: BTreeMap<i32, i64>,
    /// `card_id` -> that printing's demand + catalog row.
    pub printings: HashMap<i32, PrintingDemand>,
}

impl Group {
    /// The largest one deck's demand for the group (`0` for an empty group).
    pub fn hungriest(&self) -> i64 {
        self.per_deck.values().copied().max().unwrap_or(0)
    }
}

/// `(required, needed)` for one group under a demand mode — what the wire reports as wanted,
/// and the shortfall to buy (the caller drops a group whose `required` or `needed` is not
/// positive). `total` is every deck's demand, `hungriest` the largest single deck's, `scoped`
/// the scoped deck's when there is a scope, and `owned` the supply in the list's matching mode.
///
/// - **`sum`** (issue #499's rule): unscoped, `total − owned`; scoped, the deck's **share** of
///   that cross-deck shortfall, `min(scoped, total − owned)` — two decks sharing one owned
///   copy are both told they need one, since both can't hold it at once.
/// - **`max`** ("I move cards between decks"): unscoped, `hungriest − owned` — the copies the
///   neediest deck lacks, so moving cards covers everyone else; scoped, `scoped − owned` —
///   each deck judged on its own, because the copies move to it.
pub(super) fn shortfall(
    demand: NeedDemand,
    total: i64,
    hungriest: i64,
    scoped: Option<i64>,
    owned: i64,
) -> (i64, i64) {
    match (demand, scoped) {
        (NeedDemand::Sum, None) => (total, total - owned),
        (NeedDemand::Sum, Some(scoped)) => (scoped, scoped.min(total - owned)),
        (NeedDemand::Max, None) => (hungriest, hungriest - owned),
        (NeedDemand::Max, Some(scoped)) => (scoped, scoped - owned),
    }
}

/// What `needed` copies cost at the price the decks hold the card at, in cents. `lines` is
/// each held `(finish price, copies wanted in that finish)` pair over every contributing
/// printing; the priced pairs give a per-copy price — the decks' own demand valued as held,
/// divided by the copies that valuation covers — and the shortfall is charged at it,
/// rounded to the nearest cent. `None` when no held finish with copies is priced: which of
/// the wanted copies are the missing ones is unknowable, so the honest price of the
/// shortfall is the average the deck pays, not a guess at a finish, and it can only be
/// stated when there is a priced copy to average.
pub(super) fn held_cost_cents(needed: i64, lines: &[(Option<i128>, i64)]) -> Option<i128> {
    let mut priced_cents: i128 = 0;
    let mut priced_copies: i128 = 0;
    for &(price, copies) in lines {
        if copies <= 0 {
            continue;
        }
        if let Some(cents) = price {
            priced_cents += cents * i128::from(copies);
            priced_copies += i128::from(copies);
        }
    }
    if priced_copies == 0 {
        return None;
    }
    // `needed × (priced_cents / priced_copies)`, rounded half-up in integer arithmetic.
    let numerator = i128::from(needed) * priced_cents * 2 + priced_copies;
    Some(numerator / (priced_copies * 2))
}

/// The list's totals: sizes, and each money column summed over the entries that carry it
/// (`null` when none does), with the count of entries that don't so a client can say when
/// a total is a floor.
pub(super) fn fold_totals(data: &[NeededCard]) -> NeededTotals {
    fn sum(prices: impl Iterator<Item = Option<i128>>) -> (Option<i128>, i64) {
        let mut total: Option<i128> = None;
        let mut unpriced = 0;
        for price in prices {
            match price {
                Some(cents) => total = Some(total.unwrap_or(0) + cents),
                None => unpriced += 1,
            }
        }
        (total, unpriced)
    }
    let (held, held_unpriced) = sum(data.iter().map(|e| price_cents(e.held_usd.as_deref())));
    let (cheapest, cheapest_unpriced) =
        sum(data.iter().map(|e| price_cents(e.cheapest_usd.as_deref())));
    NeededTotals {
        cards: data.len() as i64,
        copies: data.iter().map(|e| e.needed).sum(),
        held_usd: held.map(format_cents),
        held_unpriced_cards: held_unpriced,
        cheapest_usd: cheapest.map(format_cents),
        cheapest_unpriced_cards: cheapest_unpriced,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn held_cost_charges_the_shortfall_at_the_decks_own_per_copy_price() {
        // One printing, regular only: 3 needed at $1.50 = $4.50.
        assert_eq!(
            held_cost_cents(3, &[(Some(150), 4), (Some(500), 0)]),
            Some(450)
        );
        // Held two ways — 2 regular at $1.00 and 2 foil at $5.00 — is $3.00 a copy, and
        // three missing copies are charged at that: $9.00, never "the cheap ones are the
        // ones you own" nor the dear ones.
        assert_eq!(
            held_cost_cents(3, &[(Some(100), 2), (Some(500), 2)]),
            Some(900)
        );
        // Rounds to the nearest cent: 1 needed at (0.01×1 + 0.02×2)/3 = 1.666… cents -> 2.
        assert_eq!(held_cost_cents(1, &[(Some(1), 1), (Some(2), 2)]), Some(2));
    }

    #[test]
    fn held_cost_averages_only_over_priced_copies_and_is_none_when_none_are() {
        // The unpriced foil copies don't drag the average down to a fraction of the regular
        // price: 2 needed at the $2.00 the priced copies cost = $4.00.
        assert_eq!(held_cost_cents(2, &[(Some(200), 1), (None, 3)]), Some(400));
        // A finish with a price but no wanted copies is not "held", so it prices nothing.
        assert_eq!(held_cost_cents(2, &[(Some(200), 0), (None, 3)]), None);
        // Nothing priced: unpriced, never $0.00.
        assert_eq!(held_cost_cents(2, &[(None, 1), (None, 1)]), None);
        assert_eq!(held_cost_cents(2, &[]), None);
    }

    #[test]
    fn sum_demand_totals_every_deck_and_a_scope_takes_its_share() {
        // Four decks want one Sol Ring each (total 4, hungriest 1); one is owned.
        assert_eq!(shortfall(NeedDemand::Sum, 4, 1, None, 1), (4, 3));
        // Scoped, each deck's share of the 3-copy shortfall is its own 1.
        assert_eq!(shortfall(NeedDemand::Sum, 4, 1, Some(1), 1), (1, 1));
        // A deck wanting more than the whole shortfall is capped at it: A wants 3, B 1, one
        // owned -> shortfall 3; A's share 3, B's share 1.
        assert_eq!(shortfall(NeedDemand::Sum, 4, 3, Some(3), 1), (3, 3));
        assert_eq!(shortfall(NeedDemand::Sum, 4, 3, Some(1), 1), (1, 1));
        // Covered: nothing needed (the caller drops the group).
        assert_eq!(shortfall(NeedDemand::Sum, 4, 1, Some(1), 4).1, 0);
    }

    #[test]
    fn max_demand_reads_the_hungriest_deck_and_judges_a_scoped_deck_alone() {
        // Four decks want one Sol Ring each, one owned: moving it covers every deck.
        assert_eq!(shortfall(NeedDemand::Max, 4, 1, None, 1), (1, 0));
        assert_eq!(shortfall(NeedDemand::Max, 4, 1, Some(1), 1), (1, 0));
        // A deck wanting 3 with 1 owned lacks 2, whatever the other decks want.
        assert_eq!(shortfall(NeedDemand::Max, 4, 3, None, 1), (3, 2));
        assert_eq!(shortfall(NeedDemand::Max, 4, 3, Some(3), 1), (3, 2));
        // Scoped to the deck wanting 1: covered by the owned copy, never "its share" of the
        // other deck's shortfall.
        assert_eq!(shortfall(NeedDemand::Max, 4, 3, Some(1), 1), (1, 0));
        // Nothing owned: the scoped deck needs all of its own demand.
        assert_eq!(shortfall(NeedDemand::Max, 4, 3, Some(1), 0), (1, 1));
        // Unscoped, `max` never needs more than `sum` (the hungriest deck is part of the
        // total); scoped, a deck's copies are its own either way, so it never needs more
        // than it wants.
        for (total, hungriest, scoped, owned) in [(4, 1, 1, 0), (5, 3, 2, 1), (2, 2, 2, 0)] {
            assert!(
                shortfall(NeedDemand::Max, total, hungriest, None, owned).1
                    <= shortfall(NeedDemand::Sum, total, hungriest, None, owned).1
            );
            assert!(shortfall(NeedDemand::Max, total, hungriest, Some(scoped), owned).1 <= scoped);
        }
    }
}
