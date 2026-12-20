//! The import's pure algorithm: order the entries, decide which get a copy (and which copy),
//! and lay them out from a start slot — no database, so every rule is unit-tested here.
//!
//! - **Order** ([`order_entries`]): `number` is the set listing's collector order (numeric
//!   part, unnumbered last, then the raw number) with the set code first, so a product
//!   spanning sets reads set by set; `name` is case-insensitive, ties in that collector order;
//!   `type` buckets by the primary type ([`primary_type`], the collection breakdown's reading —
//!   an artifact creature files under Artifact) in [`TYPE_ORDER`], other types after them
//!   alphabetically, a line naming no type last; then name.
//! - **Fill** ([`plan`]): a standalone binder places every entry as stated; a linked binder
//!   covers an entry from the free copies of its grid identity ([`Inventory::cover`], two
//!   passes: every entry's exact printing first, then — for the entries still uncovered — a
//!   held foil-★ or base of the same grid row; the entry's stated finish before the other) —
//!   each free copy consumed once, so a fallback never takes a later entry's own copy; `owned` leaves an uncovered entry
//!   unplaced, `all` places the entry's own printing as stated and counts it `uncovered`.
//! - **Layout**: [`start_position`] — `0` for a binder with no page slot taken, else one past
//!   the last filled or reserved **page** slot (`next_slot` — the cover's negative positions
//!   are never read, so an import never lands on the cover) or the first slot of the following page (`next_page`).
//!   With gaps, entry *i* sits at `start + i` and an unplaced entry becomes a reservation;
//!   without, the placed entries pack from `start`. It fits iff `start + needed ≤`
//!   [`MAX_BINDER_SLOTS`] — the caller refuses rather than truncates.

use std::cmp::Ordering;
use std::collections::HashMap;

use crate::handlers::shared::type_line::primary_type;

use super::super::MAX_BINDER_SLOTS;
use super::super::allocation::FinishKey;
use super::{BinderImportOrder, BinderImportStart};

/// The primary types in the order a `type` import files them; any other type follows,
/// alphabetically, and a type line naming none comes last.
pub(crate) const TYPE_ORDER: &[&str] = &[
    "creature",
    "planeswalker",
    "battle",
    "instant",
    "sorcery",
    "artifact",
    "enchantment",
    "land",
];

/// One entry of the source: a printing to place (or reserve a slot for).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    /// The printing (`cards.id`).
    pub card_id: i32,
    /// Its grid identity: `COALESCE(folded_onto_id, id)` — a foil-★ shares its base's.
    pub grid_id: i32,
    /// The finish the source states (a set: foil only for a foil-only printing).
    pub foil: bool,
    pub name: String,
    pub type_line: Option<String>,
    pub set_code: String,
    pub collector_number: String,
    pub collector_number_int: Option<i32>,
}

impl Entry {
    /// What the collection's cover reads of this entry.
    pub(crate) fn want(&self) -> Want {
        Want {
            card_id: self.card_id,
            grid_id: self.grid_id,
            foil: self.foil,
        }
    }
}

/// What [`Inventory::cover`] needs of one slot to fill: the printing, its grid identity and the
/// finish asked for (tried first, then the other). An import entry is one
/// ([`Entry::want`]); so is a reserved slot the fill-the-gaps route covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Want {
    /// The printing (`cards.id`).
    pub card_id: i32,
    /// Its grid identity: `COALESCE(folded_onto_id, id)` — a foil-★ shares its base's.
    pub grid_id: i32,
    /// The finish asked for first.
    pub foil: bool,
}

/// Collector order: set, the numeric part (unnumbered last), the raw number, then the id.
fn number_order(a: &Entry, b: &Entry) -> Ordering {
    let key = |e: &Entry| (e.collector_number_int.is_none(), e.collector_number_int);
    a.set_code
        .cmp(&b.set_code)
        .then_with(|| key(a).cmp(&key(b)))
        .then_with(|| a.collector_number.cmp(&b.collector_number))
        .then_with(|| a.card_id.cmp(&b.card_id))
}

fn name_key(e: &Entry) -> String {
    e.name.to_lowercase()
}

/// The `type` bucket of an entry: its rank in [`TYPE_ORDER`], then other types by name, then
/// none.
fn type_bucket(e: &Entry) -> (usize, String) {
    match primary_type(e.type_line.as_deref()) {
        Some(t) => {
            let t = t.to_ascii_lowercase();
            match TYPE_ORDER.iter().position(|known| *known == t) {
                Some(rank) => (rank, String::new()),
                None => (TYPE_ORDER.len(), t),
            }
        }
        None => (TYPE_ORDER.len() + 1, String::new()),
    }
}

/// Sort the entries for `order` (stable and total: the id breaks every tie).
pub(crate) fn order_entries(entries: &mut [Entry], order: BinderImportOrder) {
    match order {
        BinderImportOrder::Number => entries.sort_by(number_order),
        BinderImportOrder::Name => entries.sort_by(|a, b| {
            name_key(a)
                .cmp(&name_key(b))
                .then_with(|| number_order(a, b))
        }),
        BinderImportOrder::Type => entries.sort_by(|a, b| {
            type_bucket(a)
                .cmp(&type_bucket(b))
                .then_with(|| name_key(a).cmp(&name_key(b)))
                .then_with(|| number_order(a, b))
        }),
    }
}

/// The collection's free copies for a linked binder: per `(printing, finish)` what is owned
/// minus what the owner's linked binders already hold (never below zero), and per grid
/// identity the held printings that share it.
#[derive(Debug, Default, Clone)]
pub(crate) struct Inventory {
    /// Free copies per `(card, foil)`.
    pub free: HashMap<FinishKey, i64>,
    /// Held printings per grid id, ascending.
    pub by_grid: HashMap<i32, Vec<i32>>,
}

impl Inventory {
    /// Build from the held printings `(card id, grid id)` and the owned / allocated counts.
    pub(crate) fn new(
        held: &[(i32, i32)],
        owned: &HashMap<FinishKey, i64>,
        allocated: &HashMap<FinishKey, i64>,
    ) -> Self {
        let mut by_grid: HashMap<i32, Vec<i32>> = HashMap::new();
        let mut free = HashMap::new();
        for &(card_id, grid_id) in held {
            let ids = by_grid.entry(grid_id).or_default();
            if !ids.contains(&card_id) {
                ids.push(card_id);
            }
            for foil in [false, true] {
                let key = (card_id, foil);
                let owned = owned.get(&key).copied().unwrap_or(0);
                let allocated = allocated.get(&key).copied().unwrap_or(0);
                free.insert(key, (owned - allocated).max(0));
            }
        }
        for ids in by_grid.values_mut() {
            ids.sort_unstable();
        }
        Self { free, by_grid }
    }

    /// Consume one free copy of `card_id` itself, if any: the stated finish, then the other.
    fn take_printing(&mut self, card_id: i32, stated_foil: bool) -> Option<FinishKey> {
        for foil in [stated_foil, !stated_foil] {
            if let Some(count) = self.free.get_mut(&(card_id, foil))
                && *count > 0
            {
                *count -= 1;
                return Some((card_id, foil));
            }
        }
        None
    }

    /// Consume one free copy of `entry`'s **exact** printing, if any (stated finish first).
    fn take_exact(&mut self, entry: &Want) -> Option<FinishKey> {
        self.take_printing(entry.card_id, entry.foil)
    }

    /// Consume one free copy of **another** held printing of `entry`'s grid row (a held
    /// foil-★ for its base, or the base for a listed ★), ascending id, each in the stated
    /// finish first.
    fn take_fallback(&mut self, entry: &Want) -> Option<FinishKey> {
        let others: Vec<i32> = self
            .by_grid
            .get(&entry.grid_id)
            .map(|ids| {
                ids.iter()
                    .copied()
                    .filter(|id| *id != entry.card_id)
                    .collect()
            })
            .unwrap_or_default();
        others
            .into_iter()
            .find_map(|card_id| self.take_printing(card_id, entry.foil))
    }

    /// Cover every entry in two passes, so a fallback never takes a copy a later entry needs
    /// as its own: pass 1 gives each entry only its exact printing, pass 2 runs the grid-row
    /// fallback for the entries still uncovered (both in entry order).
    pub(crate) fn cover(&mut self, entries: &[Want]) -> Vec<Option<FinishKey>> {
        let mut covers: Vec<Option<FinishKey>> =
            entries.iter().map(|e| self.take_exact(e)).collect();
        for (entry, cover) in entries.iter().zip(covers.iter_mut()) {
            if cover.is_none() {
                *cover = self.take_fallback(entry);
            }
        }
        covers
    }
}

/// What gets a copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fill {
    /// A standalone binder: every entry, as stated, never against the collection.
    Standalone,
    /// A linked binder, only the entries the collection has a free copy of.
    LinkedOwned,
    /// A linked binder, every entry; the ones not covered are counted `uncovered`.
    LinkedAll,
}

/// The import, laid out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Plan {
    pub total: i64,
    pub start: i32,
    /// `(slot, (card, foil))` in entry order.
    pub placements: Vec<(i32, FinishKey)>,
    /// `(slot, card)` reserved for an unplaced entry, in entry order.
    pub reservations: Vec<(i32, i32)>,
    pub uncovered: i64,
    pub slots_needed: i64,
    pub slots_available: i64,
    pub fits: bool,
}

/// The first slot an import uses: `0` when nothing is filled or reserved, else one past the
/// last taken slot (`NextSlot`) or the first slot of the page after its page (`NextPage`).
pub(crate) fn start_position(
    last_taken: Option<i32>,
    page_size: i32,
    start: BinderImportStart,
) -> i32 {
    let Some(last) = last_taken else {
        return 0;
    };
    match start {
        BinderImportStart::NextSlot => last + 1,
        BinderImportStart::NextPage => {
            let page_size = page_size.max(1);
            (last / page_size + 1) * page_size
        }
    }
}

/// Plan the import of `entries` (already ordered) from `start`. `inventory` is read only for
/// the linked fills.
pub(crate) fn plan(
    entries: &[Entry],
    fill: Fill,
    inventory: &mut Inventory,
    leave_gaps: bool,
    start: i32,
) -> Plan {
    let mut placements = Vec::new();
    let mut reservations = Vec::new();
    let mut uncovered = 0i64;
    let mut next = start;
    // The collection's cover for each entry, decided before the layout (which keeps entry
    // order); a standalone binder reads none.
    let covers = match fill {
        Fill::Standalone => vec![None; entries.len()],
        Fill::LinkedOwned | Fill::LinkedAll => {
            let wants: Vec<Want> = entries.iter().map(Entry::want).collect();
            inventory.cover(&wants)
        }
    };
    for (i, (entry, cover)) in entries.iter().zip(covers).enumerate() {
        let slot = if leave_gaps {
            start + i32::try_from(i).unwrap_or(i32::MAX - start)
        } else {
            next
        };
        let copy = match fill {
            Fill::Standalone => Some((entry.card_id, entry.foil)),
            Fill::LinkedOwned => cover,
            Fill::LinkedAll => Some(cover.unwrap_or_else(|| {
                uncovered += 1;
                (entry.card_id, entry.foil)
            })),
        };
        match copy {
            Some(key) => {
                placements.push((slot, key));
                next += 1;
            }
            None if leave_gaps => reservations.push((slot, entry.card_id)),
            None => {}
        }
    }
    let total = entries.len() as i64;
    let slots_needed = if leave_gaps {
        total
    } else {
        placements.len() as i64
    };
    let slots_available = i64::from(MAX_BINDER_SLOTS - start).max(0);
    Plan {
        total,
        start,
        placements,
        reservations,
        uncovered,
        slots_needed,
        slots_available,
        fits: slots_needed <= slots_available,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(card_id: i32, number: &str, name: &str, type_line: &str) -> Entry {
        Entry {
            card_id,
            grid_id: card_id,
            foil: false,
            name: name.into(),
            type_line: (!type_line.is_empty()).then(|| type_line.to_string()),
            set_code: "tst".into(),
            collector_number: number.into(),
            collector_number_int: number.trim_end_matches(['★', 'a', 'b']).parse().ok(),
        }
    }

    fn ids(entries: &[Entry]) -> Vec<i32> {
        entries.iter().map(|e| e.card_id).collect()
    }

    #[test]
    fn number_order_is_the_collector_order_set_first() {
        let mut entries = vec![
            entry(1, "10", "a", ""),
            entry(2, "2", "b", ""),
            Entry {
                collector_number_int: None,
                ..entry(3, "X", "c", "")
            },
            entry(4, "2a", "d", ""),
            Entry {
                set_code: "aaa".into(),
                ..entry(5, "99", "e", "")
            },
        ];
        order_entries(&mut entries, BinderImportOrder::Number);
        // Set "aaa" first; then 2, 2a (same numeric part, raw number tie-break), 10, X last.
        assert_eq!(ids(&entries), [5, 2, 4, 1, 3]);
    }

    #[test]
    fn name_order_is_case_insensitive_with_collector_ties() {
        let mut entries = vec![
            entry(1, "3", "beta", ""),
            entry(2, "2", "Alpha", ""),
            entry(3, "1", "alpha", ""),
        ];
        order_entries(&mut entries, BinderImportOrder::Name);
        assert_eq!(ids(&entries), [3, 2, 1]);
    }

    #[test]
    fn type_order_buckets_by_primary_type_then_name() {
        let mut entries = vec![
            entry(1, "1", "Zap", "Instant"),
            entry(2, "2", "Bear", "Creature — Bear"),
            entry(3, "3", "Golem", "Artifact Creature — Golem"),
            entry(4, "4", "Forest", "Basic Land — Forest"),
            entry(5, "5", "Ant", "Legendary Creature — Insect"),
            entry(6, "6", "Plane", "Plane — Somewhere"),
            entry(7, "7", "Blank", ""),
            entry(8, "8", "Kin", "Kindred Instant — Elf"),
            entry(9, "9", "Jace", "Legendary Planeswalker — Jace"),
        ];
        order_entries(&mut entries, BinderImportOrder::Type);
        // Creatures (by name), planeswalker, instant, artifact (the artifact creature files
        // under its leading type), land, then the other types alphabetically (kindred,
        // plane), then the line naming none.
        assert_eq!(ids(&entries), [5, 2, 9, 1, 3, 4, 8, 6, 7]);
    }

    #[test]
    fn start_is_zero_empty_else_next_slot_or_next_page() {
        assert_eq!(start_position(None, 9, BinderImportStart::NextPage), 0);
        assert_eq!(start_position(None, 9, BinderImportStart::NextSlot), 0);
        assert_eq!(start_position(Some(0), 9, BinderImportStart::NextSlot), 1);
        assert_eq!(start_position(Some(0), 9, BinderImportStart::NextPage), 9);
        assert_eq!(start_position(Some(8), 9, BinderImportStart::NextPage), 9);
        assert_eq!(start_position(Some(9), 9, BinderImportStart::NextPage), 18);
        assert_eq!(start_position(Some(40), 4, BinderImportStart::NextSlot), 41);
    }

    fn inventory(held: &[(i32, i32)], owned: &[(FinishKey, i64)]) -> Inventory {
        Inventory::new(held, &owned.iter().copied().collect(), &HashMap::new())
    }

    #[test]
    fn owned_with_gaps_reserves_the_unplaced_and_without_packs() {
        let entries: Vec<Entry> = (1..=5).map(|i| entry(i, &i.to_string(), "x", "")).collect();
        // Own 2 and 4 (one regular each).
        let mut inv = inventory(&[(2, 2), (4, 4)], &[((2, false), 1), ((4, false), 1)]);
        let p = plan(&entries, Fill::LinkedOwned, &mut inv.clone(), true, 9);
        assert_eq!(p.placements, [(10, (2, false)), (12, (4, false))]);
        assert_eq!(p.reservations, [(9, 1), (11, 3), (13, 5)]);
        assert_eq!((p.slots_needed, p.uncovered, p.fits), (5, 0, true));
        let p = plan(&entries, Fill::LinkedOwned, &mut inv, false, 9);
        assert_eq!(p.placements, [(9, (2, false)), (10, (4, false))]);
        assert!(p.reservations.is_empty());
        assert_eq!(p.slots_needed, 2);
    }

    #[test]
    fn a_held_star_covers_its_base_and_each_copy_is_used_once() {
        // Entry 1 is a base whose foil-★ (id 50) is held once, in foil; entry 2 is held
        // regular and foil; entry 3 lists card 2 again (a product listing it twice).
        let entries = vec![
            entry(1, "1", "a", ""),
            entry(2, "2", "b", ""),
            entry(2, "2", "b", ""),
            entry(2, "2", "b", ""),
        ];
        let mut inv = inventory(
            &[(50, 1), (2, 2)],
            &[((50, true), 1), ((2, false), 1), ((2, true), 1)],
        );
        let p = plan(&entries, Fill::LinkedOwned, &mut inv, false, 0);
        // The ★ is placed for the base; card 2 regular first, then foil, then nothing.
        assert_eq!(
            p.placements,
            [(0, (50, true)), (1, (2, false)), (2, (2, true))]
        );
    }

    #[test]
    fn an_exact_printing_is_never_handed_to_an_earlier_entrys_fallback() {
        // A product lists base X (id 1) then its folded ★ S (id 50), one grid row; only S is
        // held, once. S's entry gets its own copy; X's fallback finds nothing left.
        let entries = vec![
            entry(1, "1", "x", ""),
            Entry {
                grid_id: 1,
                ..entry(50, "1★", "x", "")
            },
        ];
        let mut inv = inventory(&[(50, 1)], &[((50, false), 1)]);
        let p = plan(&entries, Fill::LinkedOwned, &mut inv.clone(), true, 0);
        assert_eq!(p.placements, [(1, (50, false))]);
        assert_eq!(p.reservations, [(0, 1)]);
        let p = plan(&entries, Fill::LinkedAll, &mut inv, true, 0);
        assert_eq!(p.placements, [(0, (1, false)), (1, (50, false))]);
        assert_eq!(p.uncovered, 1);
    }

    #[test]
    fn all_counts_the_uncovered_and_already_allocated_copies_are_not_free() {
        let entries = vec![entry(1, "1", "a", ""), entry(2, "2", "b", "")];
        // Card 1 owned once but already in another linked binder; card 2 owned once.
        let mut inv = Inventory::new(
            &[(1, 1), (2, 2)],
            &HashMap::from([((1, false), 1), ((2, false), 1)]),
            &HashMap::from([((1, false), 1)]),
        );
        let p = plan(&entries, Fill::LinkedAll, &mut inv, true, 0);
        assert_eq!(p.placements, [(0, (1, false)), (1, (2, false))]);
        assert_eq!(p.uncovered, 1);
        assert!(p.reservations.is_empty());
    }

    #[test]
    fn standalone_places_every_entry_as_stated_and_overflow_does_not_fit() {
        let entries = vec![
            Entry {
                foil: true,
                ..entry(1, "1", "a", "")
            },
            entry(2, "2", "b", ""),
        ];
        let p = plan(
            &entries,
            Fill::Standalone,
            &mut Inventory::default(),
            false,
            MAX_BINDER_SLOTS - 2,
        );
        assert_eq!(
            p.placements,
            [
                (MAX_BINDER_SLOTS - 2, (1, true)),
                (MAX_BINDER_SLOTS - 1, (2, false))
            ]
        );
        assert!(p.fits);
        let p = plan(
            &entries,
            Fill::Standalone,
            &mut Inventory::default(),
            false,
            MAX_BINDER_SLOTS - 1,
        );
        assert_eq!((p.slots_needed, p.slots_available, p.fits), (2, 1, false));
        // A start past the end has nothing available.
        let p = plan(
            &entries,
            Fill::Standalone,
            &mut Inventory::default(),
            false,
            MAX_BINDER_SLOTS + 8,
        );
        assert_eq!((p.slots_available, p.fits), (0, false));
    }
}
