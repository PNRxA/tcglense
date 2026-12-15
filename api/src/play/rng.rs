//! The table's randomness: shuffles, dice, coins, the at-random picks (cards from a hand or a
//! public zone, a player) and card-instance ids. Every random outcome at the table is drawn
//! here, by the engine — never supplied or seeded by a client.
//!
//! Nothing here is seeded on the wire (unlike the goldfish / booster opener, whose
//! `shared/rng.rs` SplitMix64 stream *is* a contract), so `rand` from OS entropy is fine —
//! a shuffle only has to be fair, never reproducible.

use std::collections::BTreeMap;

use rand::{RngExt, SeedableRng};

use crate::play::types::{CardId, CardInstance};

/// One room's RNG. Not persisted; a hydrated room gets a fresh one.
pub struct PlayRng {
    inner: rand::rngs::StdRng,
}

impl PlayRng {
    /// Seeded from OS entropy.
    pub fn from_entropy() -> Self {
        Self {
            inner: rand::make_rng(),
        }
    }

    /// Deterministic, from a fixed seed — for tests only: a live table is always seeded from
    /// OS entropy ([`Self::from_entropy`]), never reproducibly.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn seeded(seed: u64) -> Self {
        Self {
            inner: rand::rngs::StdRng::seed_from_u64(seed),
        }
    }

    /// Uniform in `0..n` (`n >= 1`).
    pub fn below(&mut self, n: u32) -> u32 {
        if n <= 1 {
            return 0;
        }
        self.inner.random_range(0..n)
    }

    /// Fisher–Yates in place.
    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        let len = items.len();
        if len < 2 {
            return;
        }
        // Walk down from the last index, swapping each slot with a uniformly chosen slot at
        // or below it — the textbook inside-out-free Fisher–Yates, written out rather than
        // pulled from `rand::seq` so the one source of randomness stays this struct.
        for i in (1..len).rev() {
            let j = self.below_usize(i + 1);
            items.swap(i, j);
        }
    }

    /// `k` distinct indices drawn uniformly without replacement from `0..n`, in the order
    /// drawn (`k` is clamped to `n`) — a partial Fisher–Yates: the first `k` steps of a
    /// shuffle of `0..n`, so every `k`-subset (and every order of it) is equally likely.
    pub fn sample(&mut self, n: usize, k: usize) -> Vec<usize> {
        let k = k.min(n);
        let mut pool: Vec<usize> = (0..n).collect();
        for i in 0..k {
            let j = i + self.below_usize(n - i);
            pool.swap(i, j);
        }
        pool.truncate(k);
        pool
    }

    /// A fresh random card-instance id not already in `taken` (never 0).
    pub fn card_id(&mut self, taken: &BTreeMap<CardId, CardInstance>) -> CardId {
        loop {
            let id: CardId = self.inner.random();
            if id != 0 && !taken.contains_key(&id) {
                return id;
            }
        }
    }

    /// Uniform in `0..n` for a length (`n >= 1`); the table never holds more than a few
    /// thousand cards, but the cast is done once, here, rather than at every call site.
    fn below_usize(&mut self, n: usize) -> usize {
        if n <= 1 {
            return 0;
        }
        if n <= u32::MAX as usize {
            self.below(n as u32) as usize
        } else {
            self.inner.random_range(0..n)
        }
    }
}

impl Default for PlayRng {
    fn default() -> Self {
        Self::from_entropy()
    }
}

impl std::fmt::Debug for PlayRng {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PlayRng")
    }
}

#[cfg(test)]
mod tests {
    use super::PlayRng;

    #[test]
    fn sample_draws_distinct_indices_clamped_to_the_pool() {
        let mut rng = PlayRng::seeded(1);
        for (n, k, expected) in [(0, 3, 0), (5, 0, 0), (5, 3, 3), (5, 5, 5), (5, 9, 5)] {
            let picked = rng.sample(n, k);
            assert_eq!(picked.len(), expected, "n {n} k {k}");
            let mut unique = picked.clone();
            unique.sort_unstable();
            unique.dedup();
            assert_eq!(unique.len(), picked.len(), "repeated: {picked:?}");
            assert!(picked.iter().all(|i| *i < n.max(1)), "{picked:?}");
        }
    }

    #[test]
    fn sample_favours_no_index() {
        // 700 seeded draws of one index out of seven: every index turns up, each within a
        // loose ±50% of the expected 100 — a bias toward the front would blow that bound.
        let mut counts = [0u32; 7];
        for seed in 0..700 {
            let mut rng = PlayRng::seeded(seed);
            counts[rng.sample(7, 1)[0]] += 1;
        }
        assert!(counts.iter().all(|c| (50..=150).contains(c)), "{counts:?}");
    }
}
