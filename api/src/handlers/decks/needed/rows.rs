//! The shopping-list fold's orchestration, past the reads: demand rows folded into groups
//! ([`group_demand`]) and the groups compared with the collection's supply, priced and sorted
//! ([`shortfall_rows`]). Both the decks' list ([`super::needed_rows`]) and a precon's missing
//! cards ([`super::precon_shortfall_rows`]) run these two halves, so "what is short" is decided
//! once whatever the demand is.

use std::collections::{HashMap, HashSet};

use crate::entities::card;
use crate::error::AppError;
use crate::handlers::shared::load_cheapest_by_oracle;
use crate::handlers::shared::valuation::{cheapest_single_cents, format_cents, price_cents};
use crate::state::AppState;

use super::super::{NeedDemand, NeedMode, NeededCardDeck};
use super::NeededRow;
use super::fold::{Demand, Group, PrintingDemand, held_cost_cents, shortfall};
use super::scan::{Supply, identity_key, representative};

/// One row of demand the fold reads: which source wants it (a deck id, or [`super::PRECON_SOURCE`]),
/// whether it is in the reported scope, its catalog row, and the copies by finish.
pub(super) struct DemandRow {
    pub source: i32,
    pub in_scope: bool,
    pub card: card::Model,
    pub regular: i64,
    pub foil: i64,
}

/// How [`shortfall_rows`] reads the groups: the matching mode the groups were keyed by, the
/// demand mode, and whether a scope decides what is reported.
#[derive(Clone, Copy)]
pub(super) struct FoldOptions {
    pub mode: NeedMode,
    pub demand: NeedDemand,
    pub scoped: bool,
}

/// Fold demand rows into groups keyed by the mode's grouping, tracking the total copies
/// wanted (by every source, and by the scoped one), each source's own demand (its keys are
/// the wanting decks; its maximum is what `demand=max` reads), and each contributing
/// printing's demand by finish — the per-finish split is what prices the shortfall as the
/// decks hold it, and the copies pick the representative card the `card` mode shows.
pub(super) fn group_demand(
    rows: impl IntoIterator<Item = DemandRow>,
    mode: NeedMode,
) -> HashMap<String, Group> {
    let mut groups: HashMap<String, Group> = HashMap::new();
    for row in rows {
        let demand = Demand {
            regular: row.regular,
            foil: row.foil,
        };
        let key = match mode {
            NeedMode::Card => identity_key(row.card.oracle_id.as_deref(), &row.card.name),
            NeedMode::Printing => format!("p:{}", row.card.id),
        };
        let group = groups.entry(key).or_default();
        group.required += demand.copies();
        *group.per_deck.entry(row.source).or_default() += demand.copies();
        let printing = group
            .printings
            .entry(row.card.id)
            .or_insert_with(|| PrintingDemand::new(row.card));
        printing.all.add(demand);
        if row.in_scope {
            group.scoped_required += demand.copies();
            printing.scoped.add(demand);
        }
    }
    groups
}

/// Emit the shortfalls (demand beyond `supply`) of folded `groups`, priced, sorted by card
/// name — the half of the fold after the demand is gathered, shared by the decks' list and a
/// precon's. `deck_names` labels each entry's wanting sources (a source without a name, such
/// as a precon, is left out of `decks`).
pub(super) async fn shortfall_rows(
    state: &AppState,
    game: &str,
    groups: HashMap<String, Group>,
    supply: &Supply,
    options: FoldOptions,
    deck_names: &HashMap<i32, String>,
) -> Result<Vec<NeededRow>, AppError> {
    let FoldOptions {
        mode,
        demand: demand_mode,
        scoped: is_scoped,
    } = options;
    // The cheapest printing of every identity that can reach the wire, one lookup — the
    // floor a shopper can buy at, whichever printing the deck happens to list. Scoped, only
    // the groups the scoped deck contributes to are emitted below, so only those are priced;
    // the supply comparison stays whole-account regardless.
    let oracle_ids: HashSet<&str> = groups
        .values()
        .filter(|group| !is_scoped || group.scoped_required > 0)
        .flat_map(|group| group.printings.values())
        .filter_map(|p| p.card.oracle_id.as_deref().filter(|id| !id.is_empty()))
        .collect();
    let cheapest_by_oracle = load_cheapest_by_oracle(&state.db, game, &oracle_ids).await?;

    // Emit the shortfalls (demand beyond supply), sorted by card name.
    let mut rows: Vec<NeededRow> = Vec::new();
    for (key, group) in groups {
        // Scoped, the entry's demand is what *this* deck wants; unscoped, every deck's.
        let scoped = is_scoped.then_some(group.scoped_required);
        if scoped.is_some_and(|wanted| wanted <= 0) {
            continue; // scoped: a card only the other decks want
        }
        let demand_of = |p: &PrintingDemand| if is_scoped { p.scoped } else { p.all };

        // The representative printing is the one the decks (or the scoped deck) want most
        // (ties: lowest catalog id), so `card` mode shows a printing they actually
        // reference. In `printing` mode the group is a single printing, so this just
        // returns it.
        let Some(rep_id) = representative(
            group
                .printings
                .iter()
                .map(|(id, p)| (id, demand_of(p).copies())),
        ) else {
            continue; // unreachable: a demand group always has at least one printing
        };
        let owned = match mode {
            NeedMode::Card => supply.by_identity.get(&key).copied().unwrap_or(0),
            NeedMode::Printing => supply.by_printing.get(&rep_id).copied().unwrap_or(0),
        };
        // What is wanted and what is short, by the demand mode's rule (`fold::shortfall`).
        let (required, needed) = shortfall(
            demand_mode,
            group.required,
            group.hungriest(),
            scoped,
            owned,
        );
        if required <= 0 || needed <= 0 {
            continue;
        }

        // Priced as held: each contributing printing's demand at its own prices, per finish —
        // the same per-copy price under either demand mode (the module docs say why); only
        // `needed` differs.
        let held_lines: Vec<(Option<i128>, i64)> = group
            .printings
            .values()
            .flat_map(|p| {
                let demand = demand_of(p);
                [
                    (price_cents(p.card.price_usd.as_deref()), demand.regular),
                    (price_cents(p.card.price_usd_foil.as_deref()), demand.foil),
                ]
            })
            .collect();
        let held_cents = held_cost_cents(needed, &held_lines);
        // Priced at the cheapest printing: the catalog-wide floor for the identity, or — for
        // a card with no identity to find siblings by — the cheapest of the printings the
        // decks themselves run.
        let cheapest_unit = group
            .printings
            .values()
            .filter_map(|p| p.card.oracle_id.as_deref().filter(|id| !id.is_empty()))
            .next()
            .and_then(|oracle_id| cheapest_by_oracle.get(oracle_id).copied())
            .or_else(|| {
                group
                    .printings
                    .values()
                    .filter_map(|p| {
                        cheapest_single_cents(
                            p.card.price_usd.as_deref(),
                            p.card.price_usd_foil.as_deref(),
                        )
                    })
                    .min()
            });
        let cheapest_cents = cheapest_unit.map(|unit| unit * i128::from(needed));

        let mut decks: Vec<NeededCardDeck> = group
            .per_deck
            .keys()
            .filter_map(|id| {
                deck_names.get(id).map(|name| NeededCardDeck {
                    id: *id,
                    name: name.clone(),
                })
            })
            .collect();
        decks.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
        let mut printings = group.printings;
        let Some(rep) = printings.remove(&rep_id) else {
            continue; // unreachable: `rep_id` came from this map
        };
        rows.push(NeededRow {
            card: rep.card,
            needed,
            required,
            owned,
            decks,
            held_usd: held_cents.map(format_cents),
            cheapest_usd: cheapest_cents.map(format_cents),
        });
    }
    // By name, then by the external id — the same order the wire sorts on, since
    // `CardResponse::id` is the external id.
    rows.sort_by(|a, b| {
        a.card
            .name
            .cmp(&b.card.name)
            .then_with(|| a.card.external_id.cmp(&b.card.external_id))
    });
    Ok(rows)
}
