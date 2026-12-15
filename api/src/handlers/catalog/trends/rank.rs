//! The pure half of the market trends: comparing two **date slices** of one price-history
//! table — every entity's prices on the baseline date and on the reference date, already in
//! integer cents — into ranked movers and aggregates. No I/O and no clock: [`rank_series`]
//! is a function of its slices (plus, for singles, the catalog metadata that folds out the
//! foil-★ variants and groups by set and rarity), which is what the unit tests pin.
//!
//! Two per-entity finish rules, deliberately different (both documented on the wire DTOs):
//!
//! - **A mover is represented by the finish that moved the most** by the list's own measure —
//!   absolute cents for the `$` lists, percent for the `%` lists — among the finishes (regular,
//!   foil) priced at **both** anchors, a tie preferring regular. That is the collection movers'
//!   rule (`handlers::collection::price_movements`), so a foil spike still surfaces.
//! - **Every aggregate counts one primary finish per entity**: regular when it is priced at
//!   both anchors, else foil when that is, else the entity is unpriced for the window and
//!   counted nowhere. Choosing the finish that moved most would bias the index and the breadth
//!   toward movement; a fixed rule keeps "the market moved X%" honest.
//!
//! Etched is a price, not a holding (`docs/invariants.md` §Cards), and the history slices do
//! not read it, so it takes no part here. All money math is integer cents; `f64` appears only
//! in the reported percentage.

use std::cmp::Ordering;
use std::collections::HashMap;

/// Integer USD cents. `i64` holds any plausible card or product price with room to sum a whole
/// catalog many times over.
pub(super) type Cents = i64;

/// How many movers each list keeps (the page shows the first few and expands to the rest).
pub(super) const TOP_N: usize = 25;

/// How many sets each "sets on the move" direction keeps.
pub(super) const TOP_SETS: usize = 10;

/// A set ranks among the sets on the move only with at least this many printings priced at
/// both anchors, so a three-card promo set whose one card doubled cannot top the list.
pub(super) const MIN_SET_PRICED: u32 = 20;

/// The allowed percentage-list price floors, in whole dollars — the `min_price` tokens. The
/// first is the default. A tiny closed set because it is part of the memo key (and the CDN's).
pub(super) const PCT_FLOORS_USD: [u32; 4] = [1, 5, 20, 100];

/// The price tiers the singles index is split by, bucketed on the **baseline** price of the
/// primary finish: `(wire key, exclusive upper bound in cents)`; the last tier is open-ended.
pub(super) const PRICE_TIERS: [(&str, Option<Cents>); 5] = [
    ("under_1", Some(100)),
    ("1_to_5", Some(500)),
    ("5_to_20", Some(2_000)),
    ("20_to_100", Some(10_000)),
    ("100_plus", None),
];

/// The rarities in display order; any other rarity string sorts after these, alphabetically.
const RARITY_ORDER: [&str; 6] = ["common", "uncommon", "rare", "mythic", "special", "bonus"];

/// A stored slice price in cents. `i32` (up to ~$21M) rather than [`Cents`] so a slice row is
/// 20 bytes, not 40: the latest slice is held for a whole price epoch (`trends/reference.rs`),
/// ~100k rows for Magic. The loader drops a price that doesn't fit, like any absurd one.
pub(super) type SliceCents = i32;

/// One entity's priced finishes on one snapshot date (`None` = unpriced that day).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SliceRow {
    pub(super) id: i32,
    pub(super) usd: Option<SliceCents>,
    pub(super) foil: Option<SliceCents>,
}

/// The catalog side a singles comparison is grouped by: each **listed** printing's set and
/// rarity, interned. A printing absent from it — a folded foil-★ variant, or a row gone since
/// the snapshot — takes no part in the comparison at all.
#[derive(Debug, Default)]
pub(super) struct CardMeta {
    /// `(card id, set index, rarity index)`, sorted by card id for a binary search.
    rows: Vec<(i32, u32, u32)>,
    sets: Vec<String>,
    rarities: Vec<String>,
}

impl CardMeta {
    /// Build from `(card id, set code, rarity)` rows in any order.
    #[cfg(test)]
    pub(super) fn from_rows(rows: impl IntoIterator<Item = (i32, String, Option<String>)>) -> Self {
        let mut builder = CardMetaBuilder::default();
        for (id, set_code, rarity) in rows {
            builder.push(id, set_code, rarity);
        }
        builder.finish()
    }

    fn lookup(&self, id: i32) -> Option<(u32, u32)> {
        self.rows
            .binary_search_by_key(&id, |row| row.0)
            .ok()
            .map(|at| (self.rows[at].1, self.rows[at].2))
    }
}

/// Builds a [`CardMeta`] a row at a time, interning set codes and rarities as they arrive, so
/// the loader never holds a page's strings past that page.
#[derive(Debug, Default)]
pub(super) struct CardMetaBuilder {
    meta: CardMeta,
    set_index: HashMap<String, u32>,
    rarity_index: HashMap<String, u32>,
}

impl CardMetaBuilder {
    pub(super) fn push(&mut self, id: i32, set_code: String, rarity: Option<String>) {
        let sets = &mut self.meta.sets;
        let set = *self.set_index.entry(set_code).or_insert_with_key(|code| {
            sets.push(code.clone());
            (sets.len() - 1) as u32
        });
        let rarities = &mut self.meta.rarities;
        let rarity = *self
            .rarity_index
            .entry(rarity.unwrap_or_default())
            .or_insert_with_key(|name| {
                rarities.push(name.clone());
                (rarities.len() - 1) as u32
            });
        self.meta.rows.push((id, set, rarity));
    }

    pub(super) fn finish(mut self) -> CardMeta {
        self.meta.rows.sort_unstable_by_key(|row| row.0);
        self.meta.rows.dedup_by_key(|row| row.0);
        self.meta.rows.shrink_to_fit();
        self.meta
    }
}

/// One entity's movement in one finish between the two anchors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Move {
    pub(super) id: i32,
    pub(super) foil: bool,
    pub(super) prev: Cents,
    pub(super) now: Cents,
    pub(super) change: Cents,
}

impl Move {
    /// The reported percentage (`None` only for a zero baseline, which the `%` lists never admit).
    pub(super) fn pct(&self) -> Option<f64> {
        pct(i128::from(self.change), i128::from(self.prev))
    }
}

/// `change / prev * 100`, or `None` for a zero baseline.
pub(super) fn pct(change: i128, prev: i128) -> Option<f64> {
    (prev != 0).then(|| change as f64 / prev as f64 * 100.0)
}

/// Totals over a group of entities, each counted once at its primary finish.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Stats {
    pub(super) priced: u32,
    pub(super) up: u32,
    pub(super) down: u32,
    pub(super) unchanged: u32,
    pub(super) prev_total: i128,
    pub(super) now_total: i128,
}

impl Stats {
    fn add(&mut self, prev: Cents, now: Cents) {
        self.priced += 1;
        match now.cmp(&prev) {
            Ordering::Greater => self.up += 1,
            Ordering::Less => self.down += 1,
            Ordering::Equal => self.unchanged += 1,
        }
        self.prev_total += i128::from(prev);
        self.now_total += i128::from(now);
    }

    pub(super) fn change(&self) -> i128 {
        self.now_total - self.prev_total
    }
}

/// The ranked percentage lists for one price floor.
#[derive(Debug, Default)]
pub(super) struct PctLists {
    /// The floor in whole dollars (one of [`PCT_FLOORS_USD`]).
    pub(super) floor_usd: u32,
    pub(super) gainers: Vec<Move>,
    pub(super) losers: Vec<Move>,
}

/// Everything one series (singles or sealed) contributes to a window's response, before the
/// entities are hydrated.
#[derive(Debug, Default)]
pub(super) struct SeriesRank {
    pub(super) gainers: Vec<Move>,
    pub(super) losers: Vec<Move>,
    /// One entry per [`PCT_FLOORS_USD`] floor, in that order.
    pub(super) pct: Vec<PctLists>,
    pub(super) market: Stats,
    /// Singles only (empty for sealed): rarity buckets in display order, only those present.
    pub(super) by_rarity: Vec<(String, Stats)>,
    /// Singles only (empty for sealed): every [`PRICE_TIERS`] bucket, always all five.
    pub(super) by_tier: Vec<(&'static str, Stats)>,
    /// Singles only: sets up / down by aggregate percent, `(set code, stats)`.
    pub(super) sets_up: Vec<(String, Stats)>,
    pub(super) sets_down: Vec<(String, Stats)>,
}

impl SeriesRank {
    /// Whether the comparison found no movement at all (the day window's fallback trigger).
    pub(super) fn has_no_movers(&self) -> bool {
        self.gainers.is_empty() && self.losers.is_empty()
    }

    /// Every entity id any list names — what must be hydrated.
    pub(super) fn mover_ids(&self) -> impl Iterator<Item = i32> + '_ {
        self.gainers
            .iter()
            .chain(&self.losers)
            .chain(
                self.pct
                    .iter()
                    .flat_map(|lists| lists.gainers.iter().chain(&lists.losers)),
            )
            .map(|m| m.id)
    }
}

/// Merge-join two id-sorted slices, calling `f` for every entity present in both.
fn for_each_pair(prev: &[SliceRow], now: &[SliceRow], mut f: impl FnMut(&SliceRow, &SliceRow)) {
    let (mut i, mut j) = (0, 0);
    while i < prev.len() && j < now.len() {
        match prev[i].id.cmp(&now[j].id) {
            Ordering::Less => i += 1,
            Ordering::Greater => j += 1,
            Ordering::Equal => {
                f(&prev[i], &now[j]);
                i += 1;
                j += 1;
            }
        }
    }
}

/// The finishes priced at both anchors, regular first: `(foil, prev, now)`.
fn finishes(prev: &SliceRow, now: &SliceRow) -> impl Iterator<Item = (bool, Cents, Cents)> {
    [(false, prev.usd, now.usd), (true, prev.foil, now.foil)]
        .into_iter()
        .filter_map(|(foil, p, n)| Some((foil, Cents::from(p?), Cents::from(n?))))
}

/// The aggregate (primary) finish: regular when priced at both anchors, else foil.
fn primary(prev: &SliceRow, now: &SliceRow) -> Option<(Cents, Cents)> {
    finishes(prev, now).next().map(|(_, p, n)| (p, n))
}

/// The `$` lists' representative: the finish with the biggest absolute change (a tie keeps
/// regular, evaluated first); `None` when it did not move.
fn best_abs(id: i32, prev: &SliceRow, now: &SliceRow) -> Option<Move> {
    let mut best: Option<Move> = None;
    for (foil, p, n) in finishes(prev, now) {
        let change = n - p;
        if best.is_none_or(|b| change.abs() > b.change.abs()) {
            best = Some(Move {
                id,
                foil,
                prev: p,
                now: n,
                change,
            });
        }
    }
    best.filter(|m| m.change != 0)
}

/// `|a.change| / a.prev` vs `|b.change| / b.prev`, exactly (cross-multiplied; both baselines
/// are positive).
fn cmp_abs_ratio(a: &Move, b: &Move) -> Ordering {
    (i128::from(a.change.abs()) * i128::from(b.prev))
        .cmp(&(i128::from(b.change.abs()) * i128::from(a.prev)))
}

/// `a.change / a.prev` vs `b.change / b.prev`, signed and exact.
fn cmp_ratio(a: &Move, b: &Move) -> Ordering {
    (i128::from(a.change) * i128::from(b.prev)).cmp(&(i128::from(b.change) * i128::from(a.prev)))
}

/// The `%` lists' representative: among the finishes whose baseline is at least `floor`, the
/// one with the biggest absolute percentage change (a tie keeps regular); `None` when none
/// qualifies or it did not move.
fn best_pct(id: i32, prev: &SliceRow, now: &SliceRow, floor: Cents) -> Option<Move> {
    let mut best: Option<Move> = None;
    for (foil, p, n) in finishes(prev, now) {
        if p < floor.max(1) {
            continue;
        }
        let candidate = Move {
            id,
            foil,
            prev: p,
            now: n,
            change: n - p,
        };
        if best.is_none_or(|b| cmp_abs_ratio(&candidate, &b) == Ordering::Greater) {
            best = Some(candidate);
        }
    }
    best.filter(|m| m.change != 0)
}

/// A bounded top-`n` accumulator: keeps at most a few multiples of `n` candidates, so ranking a
/// whole catalog never holds a third copy of it.
struct TopN<F: Fn(&Move, &Move) -> Ordering> {
    items: Vec<Move>,
    n: usize,
    cmp: F,
}

impl<F: Fn(&Move, &Move) -> Ordering> TopN<F> {
    fn new(n: usize, cmp: F) -> Self {
        Self {
            items: Vec::new(),
            n,
            cmp,
        }
    }

    fn push(&mut self, item: Move) {
        self.items.push(item);
        if self.items.len() >= self.n.max(1) * 8 {
            self.compact();
        }
    }

    fn compact(&mut self) {
        self.items.sort_by(&self.cmp);
        self.items.truncate(self.n);
    }

    fn finish(mut self) -> Vec<Move> {
        self.compact();
        self.items
    }
}

/// `$` gainers: biggest gain first, then the dearer current price, then the lower id.
fn gainer_order(a: &Move, b: &Move) -> Ordering {
    b.change
        .cmp(&a.change)
        .then(b.now.cmp(&a.now))
        .then(a.id.cmp(&b.id))
}

/// `$` losers: biggest loss first, then the dearer current price, then the lower id.
fn loser_order(a: &Move, b: &Move) -> Ordering {
    a.change
        .cmp(&b.change)
        .then(b.now.cmp(&a.now))
        .then(a.id.cmp(&b.id))
}

/// `%` gainers: biggest percent first, then the bigger cent gain, then the lower id.
fn pct_gainer_order(a: &Move, b: &Move) -> Ordering {
    cmp_ratio(b, a)
        .then(b.change.cmp(&a.change))
        .then(a.id.cmp(&b.id))
}

/// `%` losers: biggest percent drop first, then the bigger cent loss, then the lower id.
fn pct_loser_order(a: &Move, b: &Move) -> Ordering {
    cmp_ratio(a, b)
        .then(a.change.cmp(&b.change))
        .then(a.id.cmp(&b.id))
}

/// Compare two slices of one price-history table. `prev` and `now` must each be sorted by id
/// (the loader's keyset order). `meta` is the singles catalog side: `Some` restricts the
/// comparison to the printings it lists (folding out foil-★ variants) and fills the rarity,
/// tier and set breakdowns; `None` (sealed) compares every entity and leaves them empty.
pub(super) fn rank_series(
    prev: &[SliceRow],
    now: &[SliceRow],
    meta: Option<&CardMeta>,
) -> SeriesRank {
    let mut gainers = TopN::new(TOP_N, gainer_order);
    let mut losers = TopN::new(TOP_N, loser_order);
    let mut pct_lists: Vec<_> = PCT_FLOORS_USD
        .iter()
        .map(|&floor| {
            (
                Cents::from(floor) * 100,
                TopN::new(TOP_N, pct_gainer_order),
                TopN::new(TOP_N, pct_loser_order),
            )
        })
        .collect();
    let mut market = Stats::default();
    let mut tiers = [Stats::default(); PRICE_TIERS.len()];
    let mut rarities: HashMap<u32, Stats> = HashMap::new();
    let mut sets: HashMap<u32, Stats> = HashMap::new();

    for_each_pair(prev, now, |p, n| {
        let grouping = match meta {
            Some(meta) => match meta.lookup(p.id) {
                Some(found) => Some(found),
                // Not a listed printing (a folded foil-★ variant, or gone): skip it whole.
                None => return,
            },
            None => None,
        };

        if let Some(m) = best_abs(p.id, p, n) {
            if m.change > 0 {
                gainers.push(m);
            } else {
                losers.push(m);
            }
        }
        for (floor, up, down) in &mut pct_lists {
            if let Some(m) = best_pct(p.id, p, n, *floor) {
                if m.change > 0 {
                    up.push(m);
                } else {
                    down.push(m);
                }
            }
        }

        let Some((prev_cents, now_cents)) = primary(p, n) else {
            return;
        };
        market.add(prev_cents, now_cents);
        if let Some((set, rarity)) = grouping {
            let tier = PRICE_TIERS
                .iter()
                .position(|(_, bound)| bound.is_none_or(|bound| prev_cents < bound))
                .unwrap_or(PRICE_TIERS.len() - 1);
            tiers[tier].add(prev_cents, now_cents);
            rarities
                .entry(rarity)
                .or_default()
                .add(prev_cents, now_cents);
            sets.entry(set).or_default().add(prev_cents, now_cents);
        }
    });

    let mut rank = SeriesRank {
        gainers: gainers.finish(),
        losers: losers.finish(),
        pct: pct_lists
            .into_iter()
            .zip(PCT_FLOORS_USD)
            .map(|((_, up, down), floor_usd)| PctLists {
                floor_usd,
                gainers: up.finish(),
                losers: down.finish(),
            })
            .collect(),
        market,
        ..SeriesRank::default()
    };

    if let Some(meta) = meta {
        rank.by_tier = PRICE_TIERS
            .iter()
            .zip(tiers)
            .map(|((key, _), stats)| (*key, stats))
            .collect();
        let mut by_rarity: Vec<(String, Stats)> = rarities
            .into_iter()
            .map(|(index, stats)| (meta.rarities[index as usize].clone(), stats))
            .collect();
        by_rarity.sort_by(|(a, _), (b, _)| rarity_rank(a).cmp(&rarity_rank(b)).then(a.cmp(b)));
        rank.by_rarity = by_rarity;
        let (up, down) = rank_sets(
            sets.into_iter()
                .map(|(index, stats)| (meta.sets[index as usize].clone(), stats)),
        );
        rank.sets_up = up;
        rank.sets_down = down;
    }
    rank
}

/// A set code with its aggregate stats.
type RankedSet = (String, Stats);

/// A rarity's display position: the known order, then everything else.
fn rarity_rank(rarity: &str) -> usize {
    RARITY_ORDER
        .iter()
        .position(|known| *known == rarity)
        .unwrap_or(RARITY_ORDER.len())
}

/// Rank sets by aggregate percent change, each direction capped at [`TOP_SETS`]: only sets
/// with at least [`MIN_SET_PRICED`] priced printings, a positive baseline and a non-zero
/// change. Ties break toward the bigger cent move, then the set code.
fn rank_sets(sets: impl Iterator<Item = (String, Stats)>) -> (Vec<RankedSet>, Vec<RankedSet>) {
    let (mut up, mut down): (Vec<_>, Vec<_>) = sets
        .filter(|(_, s)| s.priced >= MIN_SET_PRICED && s.prev_total > 0 && s.change() != 0)
        .partition(|(_, s)| s.change() > 0);
    // `a.change / a.prev` vs `b.change / b.prev`, exact (both baselines positive; the totals
    // are far inside i128 after one multiplication).
    let ratio =
        |a: &Stats, b: &Stats| (a.change() * b.prev_total).cmp(&(b.change() * a.prev_total));
    up.sort_by(|(ca, a), (cb, b)| {
        ratio(b, a)
            .then(b.change().cmp(&a.change()))
            .then(ca.cmp(cb))
    });
    down.sort_by(|(ca, a), (cb, b)| {
        ratio(a, b)
            .then(a.change().cmp(&b.change()))
            .then(ca.cmp(cb))
    });
    up.truncate(TOP_SETS);
    down.truncate(TOP_SETS);
    (up, down)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: i32, usd: Option<SliceCents>, foil: Option<SliceCents>) -> SliceRow {
        SliceRow { id, usd, foil }
    }

    fn ids(moves: &[Move]) -> Vec<i32> {
        moves.iter().map(|m| m.id).collect()
    }

    fn floor(rank: &SeriesRank, usd: u32) -> &PctLists {
        rank.pct.iter().find(|l| l.floor_usd == usd).unwrap()
    }

    #[test]
    fn empty_slices_rank_to_an_empty_but_well_formed_series() {
        let rank = rank_series(&[], &[], None);
        assert!(rank.has_no_movers());
        assert_eq!(rank.pct.len(), PCT_FLOORS_USD.len());
        assert!(
            rank.pct
                .iter()
                .all(|l| l.gainers.is_empty() && l.losers.is_empty())
        );
        assert_eq!(rank.market, Stats::default());
        assert!(rank.by_tier.is_empty() && rank.sets_up.is_empty());

        // With catalog metadata every price tier is still present, all zero.
        let meta = CardMeta::default();
        let rank = rank_series(&[], &[row(1, Some(100), None)], Some(&meta));
        assert_eq!(rank.by_tier.len(), PRICE_TIERS.len());
        assert!(rank.by_tier.iter().all(|(_, s)| s.priced == 0));
    }

    #[test]
    fn absolute_movers_pick_the_finish_that_moved_most_and_skip_flat_or_half_priced() {
        let prev = [
            row(1, Some(1_000), Some(2_000)), // foil +900 beats regular +100
            row(2, Some(500), None),          // -200
            row(3, Some(700), Some(700)),     // flat both finishes: not a mover
            row(4, None, Some(300)),          // regular priced only now: foil decides
            row(5, Some(100), Some(100)),     // tie (+50 both): regular wins
            row(6, Some(400), None),          // missing from `now`: never compared
        ];
        let now = [
            row(1, Some(1_100), Some(2_900)),
            row(2, Some(300), None),
            row(3, Some(700), Some(700)),
            row(4, Some(5_000), Some(250)),
            row(5, Some(150), Some(150)),
            row(7, Some(10), None), // missing from `prev`
        ];
        let rank = rank_series(&prev, &now, None);
        assert_eq!(ids(&rank.gainers), vec![1, 5]);
        assert!(rank.gainers[0].foil);
        assert_eq!(rank.gainers[0].change, 900);
        assert!(!rank.gainers[1].foil, "a tie keeps the regular finish");
        assert_eq!(ids(&rank.losers), vec![2, 4]);
        assert!(
            rank.losers[1].foil,
            "the regular finish wasn't priced at the baseline"
        );
        assert_eq!(rank.losers[1].change, -50);
    }

    #[test]
    fn percentage_lists_respect_the_floor_so_pennies_never_dominate() {
        let prev = [
            row(1, Some(5), None),     // $0.05 -> $0.50: +900%, under every floor
            row(2, Some(100), None),   // $1 -> $3: +200%
            row(3, Some(2_000), None), // $20 -> $30: +50%
            row(4, Some(600), None),   // $6 -> $3: -50%
        ];
        let now = [
            row(1, Some(50), None),
            row(2, Some(300), None),
            row(3, Some(3_000), None),
            row(4, Some(300), None),
        ];
        let rank = rank_series(&prev, &now, None);
        assert_eq!(ids(&floor(&rank, 1).gainers), vec![2, 3]);
        assert_eq!(ids(&floor(&rank, 1).losers), vec![4]);
        assert_eq!(ids(&floor(&rank, 5).gainers), vec![3]);
        assert_eq!(ids(&floor(&rank, 5).losers), vec![4]);
        assert_eq!(ids(&floor(&rank, 20).gainers), vec![3]);
        assert!(floor(&rank, 20).losers.is_empty());
        assert!(floor(&rank, 100).gainers.is_empty());
        // The `$` lists have no floor: the penny card is still a (small) gainer there.
        assert_eq!(ids(&rank.gainers), vec![3, 2, 1]);
        assert_eq!(floor(&rank, 1).gainers[0].pct(), Some(200.0));
    }

    #[test]
    fn percentage_representative_is_chosen_among_qualifying_finishes_by_percent() {
        // Regular $2 -> $4 (+100%), foil $50 -> $60 (+20%, but the bigger cent move).
        let prev = [row(1, Some(200), Some(5_000))];
        let now = [row(1, Some(400), Some(6_000))];
        let rank = rank_series(&prev, &now, None);
        assert!(
            rank.gainers[0].foil,
            "the $ list takes the biggest cent move"
        );
        let one = &floor(&rank, 1).gainers[0];
        assert!(!one.foil, "the % list takes the biggest percent move");
        assert_eq!(one.change, 200);
        // At a $5 floor only the foil qualifies.
        let five = &floor(&rank, 5).gainers[0];
        assert!(five.foil);
    }

    #[test]
    fn aggregates_count_one_primary_finish_with_integer_cents() {
        let prev = [
            row(1, Some(150), Some(9_999)), // regular counts: 1.50 -> 1.75
            row(2, None, Some(1_000)),      // foil-only: 10.00 -> 9.00
            row(3, Some(333), None),        // flat
            row(4, Some(50), None),         // unpriced now: not counted
        ];
        let now = [
            row(1, Some(175), Some(1)),
            row(2, None, Some(900)),
            row(3, Some(333), None),
            row(4, None, None),
        ];
        let rank = rank_series(&prev, &now, None);
        assert_eq!(
            rank.market,
            Stats {
                priced: 3,
                up: 1,
                down: 1,
                unchanged: 1,
                prev_total: 150 + 1_000 + 333,
                now_total: 175 + 900 + 333,
            }
        );
        assert_eq!(rank.market.change(), -75);
    }

    #[test]
    fn folded_and_unlisted_printings_take_no_part_with_metadata() {
        // Card 2 is a folded foil-★ variant: absent from the listed catalog metadata.
        let meta = CardMeta::from_rows([
            (1, "aaa".to_string(), Some("rare".to_string())),
            (3, "aaa".to_string(), Some("common".to_string())),
        ]);
        let prev = [
            row(1, Some(100), None),
            row(2, None, Some(100)),
            row(3, Some(10), None),
        ];
        let now = [
            row(1, Some(200), None),
            row(2, None, Some(10_000)),
            row(3, Some(9), None),
        ];
        let rank = rank_series(&prev, &now, Some(&meta));
        assert_eq!(ids(&rank.gainers), vec![1]);
        assert_eq!(ids(&rank.losers), vec![3]);
        assert_eq!(rank.market.priced, 2);
        assert_eq!(
            rank.by_rarity
                .iter()
                .map(|(r, s)| (r.as_str(), s.priced))
                .collect::<Vec<_>>(),
            vec![("common", 1), ("rare", 1)],
            "known rarities in display order, only those present"
        );
        let tiers: Vec<(&str, u32)> = rank.by_tier.iter().map(|(k, s)| (*k, s.priced)).collect();
        assert_eq!(
            tiers,
            vec![
                ("under_1", 1),
                ("1_to_5", 1),
                ("5_to_20", 0),
                ("20_to_100", 0),
                ("100_plus", 0)
            ],
            "tiers bucket on the baseline price ($1.00 is the $1–5 tier)"
        );
    }

    #[test]
    fn sets_need_a_minimum_priced_count_and_rank_by_aggregate_percent() {
        let mut rows = Vec::new();
        let mut prev = Vec::new();
        let mut now = Vec::new();
        let mut id = 0;
        // "big": 20 cards, each 100 -> 110 (+10%). "huge": 25 cards, 1000 -> 1050 (+5%, but
        // the bigger cent move). "tiny": 3 cards that each doubled. "down": 20 cards -20%.
        for (set, count, from, to) in [
            ("big", 20, 100, 110),
            ("huge", 25, 1_000, 1_050),
            ("tiny", 3, 100, 200),
            ("down", 20, 500, 400),
        ] {
            for _ in 0..count {
                id += 1;
                rows.push((id, set.to_string(), Some("common".to_string())));
                prev.push(row(id, Some(from), None));
                now.push(row(id, Some(to), None));
            }
        }
        let meta = CardMeta::from_rows(rows);
        let rank = rank_series(&prev, &now, Some(&meta));
        let up: Vec<&str> = rank.sets_up.iter().map(|(c, _)| c.as_str()).collect();
        assert_eq!(up, vec!["big", "huge"], "tiny is under the minimum");
        let down: Vec<&str> = rank.sets_down.iter().map(|(c, _)| c.as_str()).collect();
        assert_eq!(down, vec!["down"]);
        assert_eq!(rank.sets_down[0].1.change(), -2_000);
    }

    #[test]
    fn top_n_caps_each_list_and_orders_deterministically() {
        let prev: Vec<SliceRow> = (1..=50).map(|id| row(id, Some(1_000), None)).collect();
        // Every card gains the same 100 cents: ties break on the dearer price, then the id.
        let now: Vec<SliceRow> = (1..=50).map(|id| row(id, Some(1_100), None)).collect();
        let rank = rank_series(&prev, &now, None);
        assert_eq!(rank.gainers.len(), TOP_N);
        assert_eq!(ids(&rank.gainers), (1..=TOP_N as i32).collect::<Vec<_>>());
    }
}
