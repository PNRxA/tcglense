//! The exact maths behind the group draw odds: a **multivariate hypergeometric** over a
//! library partitioned into disjoint classes, folded by a small dynamic programme. Pure —
//! no deck, no catalog, no I/O — so it is checked against brute-force enumeration below.
//!
//! The groups a caller names may overlap (a land that ramps is in both "lands" and "ramp"),
//! so the library is first cut into classes by **membership bitmask** — every copy in one
//! class belongs to exactly the same set of conditions — and the classes are disjoint by
//! construction. Drawing `n` cards without replacement then picks `j_c` copies from each
//! class `c` with probability `Π C(s_c, j_c) / C(L, n)`.
//!
//! The DP walks the classes carrying `(cards drawn so far, each condition's count)`, where a
//! count is **capped at its threshold**: at `min` for a condition with no upper bound (past
//! `min` nothing changes), at `max + 1` for one with a bound (one past `max` is "exceeded",
//! and stays exceeded) — so the state space is the product of the small caps, never the
//! library. Nothing is per-copy: a class of a thousand copies costs one loop over how many
//! of them were drawn, which is at most the cards seen.
//!
//! Weights are kept as `C(s, j) / L^j` rather than raw binomials, and the final ratio is taken
//! against `C(L, n) / L^n`, so no intermediate overflows however large the library is.

/// One condition's bounds on how many of its group's copies were seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Bounds {
    pub min: u32,
    /// `None` = no upper bound.
    pub max: Option<u32>,
}

impl Bounds {
    /// The value a count saturates at — past it, the verdict can no longer change.
    fn cap(self) -> u32 {
        match self.max {
            Some(max) => max + 1,
            None => self.min,
        }
    }

    fn holds(self, count: u32) -> bool {
        count >= self.min && self.max.is_none_or(|max| count <= max)
    }
}

/// `C(s, j) / L^j` for `j` in `0..=limit` — the class weights, scaled so they stay in range.
fn scaled_binomials(size: u64, limit: u32, library: u64) -> Vec<f64> {
    let mut weights = Vec::with_capacity(limit as usize + 1);
    let mut weight = 1.0f64;
    weights.push(weight);
    for j in 1..=u64::from(limit) {
        if j > size {
            weight = 0.0;
        } else {
            weight *= (size - j + 1) as f64 / (j as f64 * library as f64);
        }
        weights.push(weight);
    }
    weights
}

/// P(every condition holds) after seeing `n` cards, for each `n` in `0..=max_seen`.
///
/// `classes` is `(membership mask, copies)` — bit `i` set means the class counts towards
/// `bounds[i]`; a mask may repeat (the classes are merged) and mask `0` is the rest of the
/// library. The classes must sum to `library`; `max_seen` is clamped to it. At most 32
/// conditions fit a mask; callers pass a handful.
pub(crate) fn joint_curve(
    library: u64,
    classes: &[(u32, u64)],
    bounds: &[Bounds],
    max_seen: u32,
) -> Vec<f64> {
    let seen_cap = u32::try_from(library).unwrap_or(u32::MAX).min(max_seen);
    let draws = seen_cap as usize;

    // Merge classes by mask; mask 0 (in no group) is handled last, in closed form.
    let mut merged: std::collections::BTreeMap<u32, u64> = std::collections::BTreeMap::new();
    for (mask, size) in classes {
        if *size > 0 {
            *merged.entry(*mask).or_default() += size;
        }
    }
    let rest = merged.remove(&0).unwrap_or(0);

    // Mixed-radix state: digit `i` is condition `i`'s capped count.
    let radices: Vec<usize> = bounds.iter().map(|b| b.cap() as usize + 1).collect();
    let mut strides = Vec::with_capacity(radices.len());
    let mut states = 1usize;
    for radix in &radices {
        strides.push(states);
        states *= radix;
    }

    let index = |drawn: usize, state: usize| drawn * states + state;
    let mut ways = vec![0.0f64; (draws + 1) * states];
    ways[index(0, 0)] = 1.0;

    for (mask, size) in merged {
        let weights = scaled_binomials(size, seen_cap, library);
        let step = step_table(mask, states, bounds, &radices, &strides);
        let mut next = vec![0.0f64; ways.len()];
        for drawn in 0..=draws {
            let most = (draws - drawn).min(usize::try_from(size).unwrap_or(usize::MAX));
            for state in 0..states {
                let weight = ways[index(drawn, state)];
                if weight == 0.0 {
                    continue;
                }
                // One more copy of this class at a time: `step` is that move, saturating.
                let mut advanced = state;
                for (take, class_weight) in weights.iter().enumerate().take(most + 1) {
                    if take > 0 {
                        advanced = step[advanced];
                    }
                    next[index(drawn + take, advanced)] += weight * class_weight;
                }
            }
        }
        ways = next;
    }

    let rest_weights = scaled_binomials(rest, seen_cap, library);
    let total_weights = scaled_binomials(library, seen_cap, library);
    let holds: Vec<bool> = (0..states)
        .map(|state| {
            bounds.iter().enumerate().all(|(i, bound)| {
                let count = (state / strides[i]) % radices[i];
                bound.holds(count as u32)
            })
        })
        .collect();

    (0..=draws)
        .map(|seen| {
            let mut hit = 0.0f64;
            for drawn in 0..=seen {
                let from_rest = rest_weights[seen - drawn];
                if from_rest == 0.0 {
                    continue;
                }
                for (state, ok) in holds.iter().enumerate() {
                    if *ok {
                        hit += ways[index(drawn, state)] * from_rest;
                    }
                }
            }
            (hit / total_weights[seen]).clamp(0.0, 1.0)
        })
        .collect()
}

/// For every state, the state after **one** more copy of a class with membership `mask`:
/// each member condition's count goes up by one, saturating at its cap. Built once per class,
/// so the DP's inner loop is a table lookup rather than a digit decode per copy drawn.
fn step_table(
    mask: u32,
    states: usize,
    bounds: &[Bounds],
    radices: &[usize],
    strides: &[usize],
) -> Vec<usize> {
    (0..states)
        .map(|state| {
            let mut next = state;
            for (i, bound) in bounds.iter().enumerate() {
                if mask & (1 << i) == 0 {
                    continue;
                }
                let count = (state / strides[i]) % radices[i];
                if count < bound.cap() as usize {
                    next += strides[i];
                }
            }
            next
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handlers::decks::analysis::stats::draw_probability;

    fn at_least(min: u32) -> Bounds {
        Bounds { min, max: None }
    }

    fn between(min: u32, max: u32) -> Bounds {
        Bounds {
            min,
            max: Some(max),
        }
    }

    /// Every `n`-card subset of a library of individually listed copies, counted — the
    /// definition the DP must agree with. `cards[i]` is copy `i`'s membership mask.
    fn brute_force(cards: &[u32], bounds: &[Bounds], seen: usize) -> f64 {
        let total = cards.len();
        let mut hits = 0u64;
        let mut all = 0u64;
        for subset in 0u32..(1 << total) {
            if subset.count_ones() as usize != seen {
                continue;
            }
            all += 1;
            let mut counts = vec![0u32; bounds.len()];
            for (copy, mask) in cards.iter().enumerate() {
                if subset & (1 << copy) == 0 {
                    continue;
                }
                for (i, count) in counts.iter_mut().enumerate() {
                    if mask & (1 << i) != 0 {
                        *count += 1;
                    }
                }
            }
            if bounds.iter().zip(&counts).all(|(b, c)| b.holds(*c)) {
                hits += 1;
            }
        }
        hits as f64 / all as f64
    }

    fn classes_of(cards: &[u32]) -> Vec<(u32, u64)> {
        cards.iter().map(|mask| (*mask, 1)).collect()
    }

    fn check(cards: &[u32], bounds: &[Bounds]) {
        let curve = joint_curve(cards.len() as u64, &classes_of(cards), bounds, 30);
        assert_eq!(curve.len(), cards.len() + 1);
        for (seen, p) in curve.iter().enumerate() {
            let expected = brute_force(cards, bounds, seen);
            assert!(
                (p - expected).abs() < 1e-9,
                "cards {cards:?} bounds {bounds:?} seen {seen}: dp {p} vs brute {expected}"
            );
        }
    }

    #[test]
    fn one_group_is_the_plain_hypergeometric() {
        // 4 copies in 20: P(≥1) must be the stats read's own number at every depth.
        let classes = [(1u32, 4u64), (0, 16)];
        let curve = joint_curve(20, &classes, &[at_least(1)], 30);
        assert_eq!(curve.len(), 21);
        for (seen, p) in curve.iter().enumerate() {
            let expected = draw_probability(20, 4, seen as i64);
            assert!(
                (p - expected).abs() < 1e-12,
                "seen {seen}: {p} vs {expected}"
            );
        }
    }

    #[test]
    fn matches_brute_force_on_disjoint_groups() {
        // 3 lands, 2 ramp, 7 others.
        let cards = [1, 1, 1, 2, 2, 0, 0, 0, 0, 0, 0, 0];
        check(&cards, &[at_least(2), at_least(1)]);
        check(&cards, &[at_least(1)]);
        check(&cards, &[at_least(3), at_least(2)]);
    }

    #[test]
    fn matches_brute_force_on_overlapping_groups() {
        // Two copies are both groups (a land that ramps); one copy is in all three.
        let cards = [
            0b011, 0b011, 0b001, 0b001, 0b010, 0b111, 0b100, 0, 0, 0, 0, 0, 0,
        ];
        check(&cards, &[at_least(2), at_least(1)]);
        check(&cards, &[at_least(2), at_least(2), at_least(1)]);
        check(&cards, &[at_least(1), at_least(1), at_least(1)]);
    }

    #[test]
    fn matches_brute_force_with_upper_bounds() {
        let cards = [0b01, 0b01, 0b01, 0b01, 0b11, 0b10, 0b10, 0, 0, 0, 0, 0];
        // "two to three lands", and "no more than one" of an overlapping group.
        check(&cards, &[between(2, 3)]);
        check(&cards, &[between(2, 3), between(0, 1)]);
        check(&cards, &[at_least(1), between(0, 0)]);
        check(&cards, &[between(1, 1), at_least(1)]);
        // A max that can never bind is the same as no max.
        check(&cards, &[between(1, 10)]);
    }

    #[test]
    fn matches_brute_force_across_many_generated_libraries() {
        // A fixed LCG, so the cases are many but the test is deterministic.
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = |bound: u32| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((seed >> 33) % u64::from(bound)) as u32
        };
        for _ in 0..60 {
            let conditions = 1 + next(4) as usize;
            let size = 4 + next(10) as usize;
            let cards: Vec<u32> = (0..size).map(|_| next(1 << conditions)).collect();
            let bounds: Vec<Bounds> = (0..conditions)
                .map(|_| {
                    let min = next(3);
                    if next(2) == 0 {
                        Bounds {
                            min: min.max(1),
                            max: None,
                        }
                    } else {
                        between(min, min + next(3))
                    }
                })
                .collect();
            check(&cards, &bounds);
        }
    }

    #[test]
    fn classes_with_the_same_mask_merge() {
        let split = joint_curve(10, &[(1, 2), (1, 2), (0, 6)], &[at_least(2)], 30);
        let whole = joint_curve(10, &[(1, 4), (0, 6)], &[at_least(2)], 30);
        assert_eq!(split, whole);
    }

    #[test]
    fn the_curve_stops_at_the_library_or_the_cap() {
        assert_eq!(joint_curve(5, &[(1, 5)], &[at_least(1)], 30).len(), 6);
        let long = joint_curve(100, &[(1, 10), (0, 90)], &[at_least(1)], 30);
        assert_eq!(long.len(), 31);
        assert_eq!(long[0], 0.0);
        // An empty library: nothing is ever seen, so only a condition that allows zero holds.
        assert_eq!(joint_curve(0, &[], &[at_least(1)], 30), vec![0.0]);
        assert_eq!(joint_curve(0, &[], &[between(0, 2)], 30), vec![1.0]);
    }

    #[test]
    fn a_huge_library_stays_finite() {
        // Raw binomials here are far past f64; the scaled weights are not.
        let library = 2_000_000_000u64;
        let curve = joint_curve(
            library,
            &[(1, library / 2), (0, library / 2)],
            &[at_least(1)],
            30,
        );
        assert!(curve.iter().all(|p| p.is_finite()));
        assert!((curve[1] - 0.5).abs() < 1e-9);
        assert!((curve[30] - (1.0 - 0.5f64.powi(30))).abs() < 1e-6);
    }
}
