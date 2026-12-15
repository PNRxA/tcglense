//! The trade matcher's **fair suggestion** — pure, deterministic and bounded, no I/O.
//!
//! Given the priced copies each side could hand over (`receive`: what the friend holds that
//! the caller wants; `give`: what the caller holds that the friend wants), choose a sub-multiset
//! of each so the two totals are as close as possible while as much value as possible changes
//! hands.
//!
//! **The objective**, over every pair of totals `(r, g)` with both sides non-empty (`r, g > 0`
//! cents), lexicographically:
//!
//! 1. **Balanced first**: a pair is balanced when `|r − g| ≤ tolerance(max(r, g))`, the
//!    tolerance being `max($1.00, 5% of the larger total)` ([`tolerance_cents`]). Any
//!    balanced pair beats every unbalanced one.
//! 2. Among balanced pairs, **the most value traded**: the largest `min(r, g)` (what each
//!    side is guaranteed to get), then the smallest `|r − g|`.
//! 3. Among unbalanced pairs (no balanced pair exists — say one $50 card against one $1
//!    card), **the closest**: the smallest `|r − g|`, then the largest `min(r, g)`.
//! 4. Ties go to the smaller `r`, then the smaller `g` — of two equally good trades the one
//!    where the caller receives less, so a suggestion the caller proposes never shorts the
//!    friend where it needn't.
//!
//! **The search** is a subset-sum per side: each side's copies are expanded one by one (a
//! line of quantity 3 is three copies) into a reachability bitset over its achievable totals,
//! with, for every total, the first copy that reached it — enough to rebuild one selection
//! for any reachable total (that copy, then the total minus its price, which was reachable
//! before that copy, so the copies come back distinct). For a fixed `r` the best `g` is the
//! nearest reachable total at or above `r` or the nearest below it (the tolerance grows with
//! the larger total at most 5¢ a dollar, slower than the difference, so past the nearest
//! total on either side a pair only gets worse), so one sweep over the two sorted sets finds
//! the optimum. Pinned against brute force by the tests below.
//!
//! **The bounds** keep the worst case a few milliseconds whatever the holdings are: at most
//! [`MAX_CANDIDATE_COPIES`] copies a side (the most valuable kept, the cut reported), and at
//! most [`MAX_SUM_UNITS`] bits a bitset. While the larger side's candidates total no more
//! than that many cents ($10,485.76) the search is exact to the cent; past it every price is
//! rounded to a coarser unit (`resolution_cents`, the same for both sides) for the search
//! only — the totals reported are always the exact cents of the copies chosen, and whether
//! they are balanced is judged again on those exact cents.

use std::cmp::Reverse;

/// The most copies one side's suggestion considers (after expanding quantities). The most
/// valuable copies are kept; a cut is reported as `capped`.
pub(crate) const MAX_CANDIDATE_COPIES: usize = 100;

/// The largest reachability bitset (in price units) one side builds. While the larger side's
/// candidates total at most this many cents the unit is one cent (an exact search); past it
/// the unit grows so the larger side's total fits.
pub(crate) const MAX_SUM_UNITS: i128 = 1 << 20;

/// The absolute floor of the balance tolerance: $1.00.
pub(crate) const TOLERANCE_FLOOR_CENTS: i128 = 100;

/// The balance tolerance's share of the larger total, in percent.
pub(crate) const TOLERANCE_PERCENT: i128 = 5;

/// One priced line a side may hand over: an index the caller maps back to its row, the price
/// of one copy in cents, and how many copies are on offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Item {
    pub line: usize,
    pub cents: i128,
    pub quantity: i64,
}

/// One side's chosen copies: `(line, copies)` in line order, and their exact total in cents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pick {
    pub copies: Vec<(usize, i64)>,
    pub cents: i128,
    /// Whether this side had more candidate copies than [`MAX_CANDIDATE_COPIES`] (the cheapest
    /// were left out of the search).
    pub capped: bool,
}

/// The suggested trade.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Suggestion {
    pub receive: Pick,
    pub give: Pick,
    /// Whether the exact totals are within [`tolerance_cents`] of each other.
    pub balanced: bool,
    /// The tolerance at the exact totals.
    pub tolerance_cents: i128,
    /// The price unit the search ran at: `1` (exact) unless a side's total was too large.
    pub resolution_cents: i128,
}

/// The balance tolerance for a pair whose larger total is `larger` cents:
/// `max($1.00, 5% of it)` (the percentage rounded down to the cent).
pub(crate) fn tolerance_cents(larger: i128) -> i128 {
    TOLERANCE_FLOOR_CENTS.max(larger * TOLERANCE_PERCENT / 100)
}

/// The objective's sort key: a tier (balanced = 1), its two criteria, then the tie-break.
type Key = (u8, i128, i128, Reverse<i128>, Reverse<i128>);

/// The objective's sort key for a pair of totals in cents — larger is better (the module
/// docs state the order).
fn key(r: i128, g: i128) -> Key {
    let diff = (r - g).abs();
    let min = r.min(g);
    if diff <= tolerance_cents(r.max(g)) {
        (1, min, -diff, Reverse(r), Reverse(g))
    } else {
        (0, -diff, min, Reverse(r), Reverse(g))
    }
}

/// One side's candidate copies: priced above zero, the most valuable first (ties to the
/// earlier line), at most [`MAX_CANDIDATE_COPIES`]; and whether any were cut.
fn candidates(items: &[Item]) -> (Vec<(usize, i128)>, bool) {
    let mut sorted: Vec<&Item> = items
        .iter()
        .filter(|item| item.cents > 0 && item.quantity > 0)
        .collect();
    sorted.sort_by(|a, b| b.cents.cmp(&a.cents).then(a.line.cmp(&b.line)));
    let mut copies = Vec::new();
    let mut capped = false;
    for item in sorted {
        let room = MAX_CANDIDATE_COPIES - copies.len();
        let take = usize::try_from(item.quantity)
            .unwrap_or(usize::MAX)
            .min(room);
        copies.extend(std::iter::repeat_n((item.line, item.cents), take));
        if take < usize::try_from(item.quantity).unwrap_or(usize::MAX) {
            capped = true;
            break;
        }
    }
    (copies, capped)
}

/// A side's reachable totals (in units) and, per total, the 1-based index of the first copy
/// that reached it (`0` = unreached or the empty total).
struct Reach {
    bits: Vec<u64>,
    first: Vec<u8>,
}

impl Reach {
    /// The bounded subset-sum over `units` (each `≥ 1`, at most [`MAX_CANDIDATE_COPIES`] of
    /// them, so a 1-based index fits a `u8`).
    fn build(units: &[usize]) -> Self {
        let len = units.iter().sum::<usize>() + 1;
        let words = len.div_ceil(64);
        let mut bits = vec![0u64; words];
        let mut first = vec![0u8; len];
        bits[0] = 1; // the empty selection
        for (i, &unit) in units.iter().enumerate() {
            let (word_shift, bit_shift) = (unit / 64, unit % 64);
            // In place, high words first: every word read (`w − word_shift` and the one below
            // it) is at or below `w`, so it still holds the previous copy's state.
            for w in (word_shift..words).rev() {
                let src = w - word_shift;
                let mut shifted = bits[src] << bit_shift;
                if bit_shift != 0 && src > 0 {
                    shifted |= bits[src - 1] >> (64 - bit_shift);
                }
                let mut newly = shifted & !bits[w];
                bits[w] |= shifted;
                while newly != 0 {
                    let sum = w * 64 + newly.trailing_zeros() as usize;
                    if let Some(slot) = first.get_mut(sum) {
                        // `i < MAX_CANDIDATE_COPIES ≤ 254`, so this never saturates.
                        *slot = u8::try_from(i + 1).unwrap_or(u8::MAX);
                    }
                    newly &= newly - 1;
                }
            }
        }
        Self { bits, first }
    }

    /// Every reachable non-zero total, ascending.
    fn sums(&self) -> Vec<usize> {
        let mut out = Vec::new();
        for (w, &word) in self.bits.iter().enumerate() {
            let mut word = word;
            while word != 0 {
                let sum = w * 64 + word.trailing_zeros() as usize;
                if sum > 0 && sum < self.first.len() {
                    out.push(sum);
                }
                word &= word - 1;
            }
        }
        out
    }

    /// The copy indices of one selection totalling `sum` units.
    fn rebuild(&self, mut sum: usize, units: &[usize]) -> Vec<usize> {
        let mut picked = Vec::new();
        while sum > 0 {
            let Some(index) = self
                .first
                .get(sum)
                .and_then(|&slot| usize::from(slot).checked_sub(1))
            else {
                break; // unreachable for a reachable `sum`
            };
            picked.push(index);
            sum -= units[index];
        }
        picked
    }
}

/// Fold picked copy indices back into `(line, copies)` in line order, with their exact cents.
fn pick_from(indices: &[usize], copies: &[(usize, i128)], capped: bool) -> Pick {
    let mut by_line: std::collections::BTreeMap<usize, i64> = std::collections::BTreeMap::new();
    let mut cents = 0;
    for &index in indices {
        let (line, price) = copies[index];
        *by_line.entry(line).or_default() += 1;
        cents += price;
    }
    Pick {
        copies: by_line.into_iter().collect(),
        cents,
        capped,
    }
}

/// The fair trade between `receive` and `give`, or `None` when either side has no copy
/// priced above zero (a trade needs something on both sides).
pub(crate) fn suggest(receive: &[Item], give: &[Item]) -> Option<Suggestion> {
    let (r_copies, r_capped) = candidates(receive);
    let (g_copies, g_capped) = candidates(give);
    if r_copies.is_empty() || g_copies.is_empty() {
        return None;
    }
    let total = |copies: &[(usize, i128)]| copies.iter().map(|(_, cents)| cents).sum::<i128>();
    let larger = total(&r_copies).max(total(&g_copies));
    // The search unit: one cent while the larger side fits the bitset, else just coarse
    // enough that it does.
    let resolution = ((larger + MAX_SUM_UNITS - 1) / MAX_SUM_UNITS).max(1);
    let to_units = |cents: i128| -> usize {
        // Rounded to the nearest unit; at least one, so every copy can be chosen.
        usize::try_from(((cents + resolution / 2) / resolution).max(1)).unwrap_or(usize::MAX)
    };
    let r_units: Vec<usize> = r_copies.iter().map(|&(_, c)| to_units(c)).collect();
    let g_units: Vec<usize> = g_copies.iter().map(|&(_, c)| to_units(c)).collect();
    let r_reach = Reach::build(&r_units);
    let g_reach = Reach::build(&g_units);
    let r_sums = r_reach.sums();
    let g_sums = g_reach.sums();

    // For each receivable total, its nearest givable totals at-or-above and below; the best
    // pair is among those (module docs).
    let as_cents = |units: usize| i128::try_from(units).unwrap_or(i128::MAX) * resolution;
    let mut best: Option<(Key, usize, usize)> = None;
    let mut j = 0;
    for &r in &r_sums {
        while j < g_sums.len() && g_sums[j] < r {
            j += 1;
        }
        let neighbours = [g_sums.get(j), j.checked_sub(1).and_then(|k| g_sums.get(k))];
        for &g in neighbours.into_iter().flatten() {
            let candidate = key(as_cents(r), as_cents(g));
            if best.as_ref().is_none_or(|(k, _, _)| candidate > *k) {
                best = Some((candidate, r, g));
            }
        }
    }
    let (_, r, g) = best?;
    let receive = pick_from(&r_reach.rebuild(r, &r_units), &r_copies, r_capped);
    let give = pick_from(&g_reach.rebuild(g, &g_units), &g_copies, g_capped);
    let tolerance = tolerance_cents(receive.cents.max(give.cents));
    Some(Suggestion {
        balanced: (receive.cents - give.cents).abs() <= tolerance,
        tolerance_cents: tolerance,
        resolution_cents: resolution,
        receive,
        give,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(line: usize, cents: i128, quantity: i64) -> Item {
        Item {
            line,
            cents,
            quantity,
        }
    }

    /// Every way to take `0..=quantity` copies of each item: the achievable non-zero totals.
    fn brute_totals(items: &[Item]) -> Vec<i128> {
        let mut totals = vec![0i128];
        for it in items {
            let mut next = Vec::new();
            for &t in &totals {
                for n in 0..=it.quantity {
                    next.push(t + it.cents * i128::from(n));
                }
            }
            next.sort_unstable();
            next.dedup();
            totals = next;
        }
        totals.into_iter().filter(|&t| t > 0).collect()
    }

    fn brute_best(receive: &[Item], give: &[Item]) -> Option<(i128, i128)> {
        let (rs, gs) = (brute_totals(receive), brute_totals(give));
        let mut best: Option<(i128, i128)> = None;
        for &r in &rs {
            for &g in &gs {
                if best.is_none_or(|(br, bg)| key(r, g) > key(br, bg)) {
                    best = Some((r, g));
                }
            }
        }
        best
    }

    /// The pick is a real selection: within every line's quantity, and its cents add up.
    fn assert_valid(pick: &Pick, items: &[Item]) {
        let mut cents = 0;
        for &(line, copies) in &pick.copies {
            let it = items.iter().find(|i| i.line == line).expect("a known line");
            assert!(copies >= 1 && copies <= it.quantity, "{pick:?}");
            cents += it.cents * i128::from(copies);
        }
        assert_eq!(cents, pick.cents);
    }

    /// A tiny deterministic generator (SplitMix64), so the equivalence sweep is reproducible.
    struct Mix(u64);
    impl Mix {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        }
        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
    }

    fn random_side(rng: &mut Mix) -> Vec<Item> {
        let lines = 1 + rng.below(4) as usize;
        (0..lines)
            .map(|line| {
                // Mostly small prices, now and then a dear one, so both tiers get exercised.
                let cents = if rng.below(5) == 0 {
                    500 + rng.below(20_000) as i128
                } else {
                    1 + rng.below(800) as i128
                };
                item(line, cents, 1 + rng.below(3) as i64)
            })
            .collect()
    }

    #[test]
    fn the_suggestion_matches_brute_force_on_small_inputs() {
        let mut rng = Mix(0x007E_ADE5);
        for case in 0..300 {
            let receive = random_side(&mut rng);
            let give = random_side(&mut rng);
            let got = suggest(&receive, &give).expect("both sides priced");
            assert_eq!(got.resolution_cents, 1, "small inputs search exactly");
            assert_valid(&got.receive, &receive);
            assert_valid(&got.give, &give);
            let (r, g) = brute_best(&receive, &give).expect("a pair exists");
            assert_eq!(
                key(got.receive.cents, got.give.cents),
                key(r, g),
                "case {case}: {receive:?} vs {give:?} -> {got:?}, brute force ({r}, {g})"
            );
        }
    }

    #[test]
    fn a_balanced_trade_beats_a_closer_smaller_one() {
        // $10.00 vs $9.80 (within $1) trades more value than $2.00 vs $2.00.
        let receive = [item(0, 1000, 1), item(1, 200, 1)];
        let give = [item(0, 980, 1), item(1, 200, 1)];
        let got = suggest(&receive, &give).unwrap();
        assert_eq!((got.receive.cents, got.give.cents), (1200, 1180));
        assert!(got.balanced);
    }

    #[test]
    fn the_tolerance_is_a_dollar_or_five_percent() {
        assert_eq!(tolerance_cents(0), 100);
        assert_eq!(tolerance_cents(2_000), 100);
        assert_eq!(tolerance_cents(2_001), 100);
        assert_eq!(tolerance_cents(10_000), 500);
        assert_eq!(tolerance_cents(10_019), 500, "rounded down to the cent");
    }

    #[test]
    fn with_no_balanced_pair_the_closest_wins_and_is_flagged() {
        let got = suggest(&[item(0, 5_000, 1)], &[item(0, 100, 2)]).unwrap();
        assert_eq!((got.receive.cents, got.give.cents), (5_000, 200));
        assert!(!got.balanced);
        assert_eq!(got.give.copies, vec![(0, 2)]);
    }

    #[test]
    fn ties_go_to_receiving_less() {
        // $1.00 vs $1.01 and $1.01 vs $1.00 trade the same value equally closely: the
        // suggestion gives the friend the extra cent.
        let got = suggest(
            &[item(0, 100, 1), item(1, 101, 1)],
            &[item(0, 100, 1), item(1, 101, 1)],
        )
        .unwrap();
        // Everything on both sides is the best (min 201, diff 0).
        assert_eq!((got.receive.cents, got.give.cents), (201, 201));
        let got = suggest(&[item(0, 100, 1), item(1, 101, 1)], &[item(0, 101, 1)]).unwrap();
        assert_eq!((got.receive.cents, got.give.cents), (101, 101));
        let got = suggest(&[item(0, 100, 1)], &[item(0, 101, 1)]).unwrap();
        assert_eq!((got.receive.cents, got.give.cents), (100, 101));
    }

    #[test]
    fn no_suggestion_without_a_priced_copy_on_both_sides() {
        assert_eq!(suggest(&[], &[item(0, 100, 1)]), None);
        assert_eq!(suggest(&[item(0, 100, 1)], &[]), None);
        // A zero price or quantity is nothing to trade.
        assert_eq!(suggest(&[item(0, 0, 3)], &[item(0, 100, 1)]), None);
        assert_eq!(suggest(&[item(0, 100, 0)], &[item(0, 100, 1)]), None);
    }

    #[test]
    fn candidates_keep_the_most_valuable_copies_and_report_the_cut() {
        let (copies, capped) = candidates(&[item(0, 5, 500), item(1, 900, 2)]);
        assert_eq!(copies.len(), MAX_CANDIDATE_COPIES);
        assert!(capped);
        assert_eq!(&copies[..2], &[(1, 900), (1, 900)]);
        let (copies, capped) = candidates(&[item(0, 5, 98), item(1, 900, 2)]);
        assert_eq!(copies.len(), MAX_CANDIDATE_COPIES);
        assert!(!capped, "exactly at the cap is not a cut");
    }

    #[test]
    fn large_totals_search_at_a_coarser_unit_but_report_exact_cents() {
        // 100 copies at $500.01 a side: $50,001 each, past the exact range.
        let receive = [item(0, 50_001, 100)];
        let give = [item(0, 50_001, 60), item(1, 49_999, 40)];
        let got = suggest(&receive, &give).unwrap();
        assert!(got.resolution_cents > 1);
        assert_valid(&got.receive, &receive);
        assert_valid(&got.give, &give);
        assert!(got.balanced);
        // Within a unit per copy of the exact optimum (everything against everything).
        assert_eq!(got.receive.cents, 5_000_100);
        assert!(got.give.cents >= 5_000_100 - 100 * got.resolution_cents);
    }

    #[test]
    fn the_worst_case_stays_bounded() {
        // A hundred distinct dear copies a side, prices spread so the sum set is dense.
        let receive: Vec<Item> = (0..100)
            .map(|i| item(i, 900_000 + i as i128 * 7, 1))
            .collect();
        let give: Vec<Item> = (0..100)
            .map(|i| item(i, 899_000 + i as i128 * 13, 1))
            .collect();
        let started = std::time::Instant::now();
        let got = suggest(&receive, &give).unwrap();
        assert!(got.balanced);
        // Generous for a debug build on a loaded CI box; release is milliseconds.
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
    }
}
