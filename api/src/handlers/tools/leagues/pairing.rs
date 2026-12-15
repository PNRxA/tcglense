//! The pairing generator — pure: members in, pods out. No database, no clock, and the only
//! randomness is the [`PlayRng`] the caller injects (OS entropy in production, a fixed seed in
//! the tests), which is the same server-drawn shuffle the online table uses — a client never
//! supplies or seeds a pairing.
//!
//! Two shapes, decided by the pod size:
//!
//! - **Pod size 2** (one-on-one): walk the order and pair each unpaired player with the next
//!   unpaired one they haven't played yet. A bounded depth-first search backs that walk up so
//!   a rematch only happens when no rematch-free round exists (then the plain walk falls back
//!   to the next unpaired player at all). An odd count gives one
//!   player a **bye**, chosen *before* pairing: the lowest-ordered player who hasn't had one
//!   yet (else the lowest).
//! - **Pod size ≥ 3** (multiplayer pods): no byes — everyone plays. The order is chunked
//!   top-down into balanced pods (sizes differ by at most one, larger pods first); see
//!   [`pod_sizes`] for how many.
//!
//! The order itself is the method: `random` is a uniform shuffle; `swiss` shuffles and then
//! stable-sorts by points, so equal scores are paired at random and round one (everyone on
//! zero) is fully random.

use std::collections::HashSet;

use crate::play::rng::PlayRng;

use super::MAX_POD_SIZE;

/// How the round's order is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Method {
    /// Shuffle, then stable-sort by points (desc) — like scores meet like scores.
    Swiss,
    /// A uniform shuffle — any pairing is as likely as any other.
    Random,
}

impl Method {
    /// Parse the wire slug (`swiss` / `random`); absent is `swiss`.
    pub(crate) fn parse(slug: Option<&str>) -> Option<Self> {
        match slug.map(str::trim) {
            None | Some("swiss") => Some(Self::Swiss),
            Some("random") => Some(Self::Random),
            Some(_) => None,
        }
    }
}

/// One active member as the generator sees them.
#[derive(Clone, Debug)]
pub(crate) struct Entrant {
    pub id: i32,
    pub points: i64,
    /// Every member they have already shared a (non-bye) match with.
    pub opponents: HashSet<i32>,
    pub had_bye: bool,
}

/// Why no round could be drawn.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum PairingError {
    /// Fewer than two active members.
    TooFewPlayers,
}

/// Draw one round: the pods in table order, each a list of member ids in seat order. A pod of
/// one is a bye (only ever produced at pod size 2, and always last).
pub(crate) fn pair(
    entrants: Vec<Entrant>,
    pod_size: usize,
    method: Method,
    rng: &mut PlayRng,
) -> Result<Vec<Vec<i32>>, PairingError> {
    if entrants.len() < 2 {
        return Err(PairingError::TooFewPlayers);
    }
    let order = draw_order(entrants, method, rng);
    if pod_size <= 2 {
        Ok(pair_one_on_one(order))
    } else {
        Ok(chunk_pods(order, pod_size))
    }
}

/// The round's order: shuffled, then (swiss) stable-sorted by points so ties stay random.
fn draw_order(mut entrants: Vec<Entrant>, method: Method, rng: &mut PlayRng) -> Vec<Entrant> {
    rng.shuffle(&mut entrants);
    if method == Method::Swiss {
        // `sort_by_key` is stable, so the shuffle survives as the order within a score group.
        entrants.sort_by_key(|e| std::cmp::Reverse(e.points));
    }
    entrants
}

/// Pod size 2: a bye first (odd counts), then greedy rematch-avoiding pairs down the order.
fn pair_one_on_one(mut order: Vec<Entrant>) -> Vec<Vec<i32>> {
    let bye = if order.len() % 2 == 1 {
        // The lowest-ordered player who hasn't sat one out yet; if everyone has, the lowest.
        let index = order
            .iter()
            .rposition(|e| !e.had_bye)
            .unwrap_or(order.len() - 1);
        Some(order.remove(index).id)
    } else {
        None
    };

    let mut pods = rematch_free(&order).unwrap_or_else(|| greedy(&order));
    if let Some(id) = bye {
        pods.push(vec![id]);
    }
    pods
}

/// How many partial pairings [`rematch_free`] may try before giving up on a rematch-free round
/// — far above what a real pod's history needs, and a hard bound on the request's work.
const SEARCH_BUDGET: u32 = 20_000;

/// The first pairing in walk order with **no** rematch, if one exists within the budget: a
/// depth-first search that tries each player's fresh opponents nearest-first, so when the
/// plain greedy walk already avoids every rematch this is exactly that walk.
fn rematch_free(order: &[Entrant]) -> Option<Vec<Vec<i32>>> {
    fn search(
        order: &[Entrant],
        paired: &mut [bool],
        pods: &mut Vec<Vec<i32>>,
        budget: &mut u32,
    ) -> bool {
        let Some(i) = paired.iter().position(|p| !p) else {
            return true;
        };
        paired[i] = true;
        for j in i + 1..order.len() {
            if paired[j] || order[i].opponents.contains(&order[j].id) {
                continue;
            }
            if *budget == 0 {
                break;
            }
            *budget -= 1;
            paired[j] = true;
            pods.push(vec![order[i].id, order[j].id]);
            if search(order, paired, pods, budget) {
                return true;
            }
            pods.pop();
            paired[j] = false;
        }
        paired[i] = false;
        false
    }
    let mut paired = vec![false; order.len()];
    let mut pods = Vec::with_capacity(order.len() / 2);
    let mut budget = SEARCH_BUDGET;
    search(order, &mut paired, &mut pods, &mut budget).then_some(pods)
}

/// The fallback when every pairing has a rematch: walk the order, pairing each player with the
/// next unpaired one they haven't played yet, else the next unpaired at all.
fn greedy(order: &[Entrant]) -> Vec<Vec<i32>> {
    let mut paired = vec![false; order.len()];
    let mut pods = Vec::with_capacity(order.len() / 2);
    for i in 0..order.len() {
        if paired[i] {
            continue;
        }
        let unpaired_after = || (i + 1..order.len()).filter(|&j| !paired[j]);
        let fresh = unpaired_after().find(|&j| !order[i].opponents.contains(&order[j].id));
        // Even count after the bye, so a partner always exists; the fallback is a rematch.
        let Some(j) = fresh.or_else(|| unpaired_after().next()) else {
            continue;
        };
        paired[i] = true;
        paired[j] = true;
        pods.push(vec![order[i].id, order[j].id]);
    }
    pods
}

/// Pod size ≥ 3: chunk the order top-down into [`pod_sizes`], larger pods first.
fn chunk_pods(order: Vec<Entrant>, pod_size: usize) -> Vec<Vec<i32>> {
    let mut ids = order.into_iter().map(|e| e.id);
    pod_sizes(ids.len(), pod_size)
        .into_iter()
        .map(|size| ids.by_ref().take(size).collect())
        .collect()
}

/// How `n` players split into pods aiming at `pod_size` (≥ 3), largest first.
///
/// `ceil(n / pod_size)` balanced pods — unless that leaves the smallest more than one seat
/// short of `pod_size`, in which case `floor(n / pod_size)` pods (at least one) take the
/// extra players instead (five at a four-player table is one pod of five, not a three and a
/// two). Never a pod above [`MAX_POD_SIZE`] seats (the life counter's table cap): pods are
/// added until every one fits.
pub(crate) fn pod_sizes(n: usize, pod_size: usize) -> Vec<usize> {
    if n == 0 {
        return Vec::new();
    }
    let pod_size = pod_size.max(1);
    let mut pods = n.div_ceil(pod_size);
    if n / pods < pod_size.saturating_sub(1) {
        pods = (n / pod_size).max(1);
    }
    while n.div_ceil(pods) > MAX_POD_SIZE {
        pods += 1;
    }
    balanced(n, pods)
}

/// `n` split into `pods` sizes differing by at most one, larger first.
fn balanced(n: usize, pods: usize) -> Vec<usize> {
    let base = n / pods;
    let extra = n % pods;
    (0..pods)
        .map(|i| if i < extra { base + 1 } else { base })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entrant(id: i32, points: i64) -> Entrant {
        Entrant {
            id,
            points,
            opponents: HashSet::new(),
            had_bye: false,
        }
    }

    fn field(n: i32) -> Vec<Entrant> {
        (1..=n).map(|id| entrant(id, 0)).collect()
    }

    #[test]
    fn pod_sizes_balance_and_never_leave_a_pod_two_short() {
        for (n, expected) in [
            (2, vec![2]),
            (3, vec![3]),
            (4, vec![4]),
            // A three and a two would leave a pod two short of four: one pod of five instead.
            (5, vec![5]),
            (6, vec![3, 3]),
            (7, vec![4, 3]),
            (8, vec![4, 4]),
            (9, vec![3, 3, 3]),
            (10, vec![4, 3, 3]),
            (11, vec![4, 4, 3]),
            (12, vec![4, 4, 4]),
            (13, vec![4, 3, 3, 3]),
            (14, vec![4, 4, 3, 3]),
        ] {
            assert_eq!(pod_sizes(n, 4), expected, "n = {n}");
        }
        // Every split sums back to n and differs by at most one.
        for n in 1..=64 {
            for pod in 3..=12 {
                let sizes = pod_sizes(n, pod);
                assert_eq!(sizes.iter().sum::<usize>(), n, "n {n} pod {pod}");
                let (min, max) = (sizes.iter().min(), sizes.iter().max());
                assert!(max.zip(min).is_some_and(|(a, b)| a - b <= 1), "{sizes:?}");
                assert!(sizes.iter().all(|s| *s <= MAX_POD_SIZE), "{sizes:?}");
            }
        }
    }

    #[test]
    fn pod_sizes_never_exceed_the_life_counters_table_cap() {
        // At pod size 12, 13 players is two pods (7 + 6) — the ceil rule already fits.
        assert_eq!(pod_sizes(13, 12), vec![7, 6]);
        // 25 at pod size 12: ceil (3 pods of 9/8/8) leaves the smallest far short, floor gives
        // two pods of 13/12 — over the cap, so a pod is added back.
        assert_eq!(pod_sizes(25, 12), vec![9, 8, 8]);
        // 23 at pod size 12: the ceil split (12 + 11) is within one of the target, so it holds.
        assert_eq!(pod_sizes(23, 12), vec![12, 11]);
        // 14 at pod size 8: ceil (7 + 7) is within one, but 9 at pod size 8 is one pod of 9.
        assert_eq!(pod_sizes(14, 8), vec![7, 7]);
        assert_eq!(pod_sizes(9, 8), vec![9]);
    }

    #[test]
    fn fewer_than_two_players_cannot_be_paired() {
        let mut rng = PlayRng::seeded(1);
        assert_eq!(
            pair(field(1), 4, Method::Swiss, &mut rng),
            Err(PairingError::TooFewPlayers)
        );
        assert_eq!(
            pair(Vec::new(), 2, Method::Random, &mut rng),
            Err(PairingError::TooFewPlayers)
        );
    }

    #[test]
    fn every_player_is_seated_exactly_once() {
        for n in 2..=20 {
            for pod in 2..=6 {
                let mut rng = PlayRng::seeded(n as u64 * 31 + pod as u64);
                let pods = pair(field(n), pod, Method::Random, &mut rng).expect("pairs");
                let mut seen: Vec<i32> = pods.iter().flatten().copied().collect();
                seen.sort_unstable();
                assert_eq!(seen, (1..=n).collect::<Vec<_>>(), "n {n} pod {pod}");
                if pod >= 3 {
                    assert!(pods.iter().all(|p| p.len() >= 2), "no byes at pod {pod}");
                }
            }
        }
    }

    #[test]
    fn swiss_puts_like_scores_together_and_round_one_is_random() {
        // Points 9, 9, 3, 3, 0, 0, 0, 0 in pods of four: the top pod holds both 9s and both 3s.
        let entrants = vec![
            entrant(1, 0),
            entrant(2, 9),
            entrant(3, 0),
            entrant(4, 3),
            entrant(5, 9),
            entrant(6, 0),
            entrant(7, 3),
            entrant(8, 0),
        ];
        for seed in 0..20 {
            let mut rng = PlayRng::seeded(seed);
            let pods = pair(entrants.clone(), 4, Method::Swiss, &mut rng).expect("pairs");
            let mut top = pods[0].clone();
            top.sort_unstable();
            assert_eq!(top, vec![2, 4, 5, 7], "seed {seed}");
        }
        // With everyone on zero, the draw varies with the seed — the tie order is the shuffle.
        let firsts: HashSet<i32> = (0..40)
            .map(|seed| {
                let mut rng = PlayRng::seeded(seed);
                pair(field(8), 4, Method::Swiss, &mut rng).expect("pairs")[0][0]
            })
            .collect();
        assert!(firsts.len() > 3, "round one should be random: {firsts:?}");
    }

    #[test]
    fn one_on_one_avoids_a_rematch_when_a_fresh_opponent_exists() {
        // 1 and 2 have played; with four players there is always a pairing that avoids it.
        let mut entrants = field(4);
        entrants[0].opponents.insert(2);
        entrants[1].opponents.insert(1);
        for seed in 0..50 {
            let mut rng = PlayRng::seeded(seed);
            let pods = pair(entrants.clone(), 2, Method::Random, &mut rng).expect("pairs");
            for pod in &pods {
                let mut pod = pod.clone();
                pod.sort_unstable();
                assert_ne!(pod, vec![1, 2], "seed {seed}: {pods:?}");
            }
        }
        // The walk alone would pair 3-4 and leave 2-1 (a rematch); the search re-pairs the top.
        let mut ordered: Vec<Entrant> = [(3, 9), (4, 8), (2, 7), (1, 6)]
            .into_iter()
            .map(|(id, points)| entrant(id, points))
            .collect();
        ordered[2].opponents.insert(1);
        ordered[3].opponents.insert(2);
        let mut rng = PlayRng::seeded(5);
        assert_eq!(
            pair(ordered, 2, Method::Swiss, &mut rng).expect("pairs"),
            vec![vec![3, 2], vec![4, 1]]
        );

        // ...and when nobody fresh is left, the rematch still happens rather than nobody playing.
        let mut both = field(2);
        both[0].opponents.insert(2);
        both[1].opponents.insert(1);
        let mut rng = PlayRng::seeded(3);
        assert_eq!(
            pair(both, 2, Method::Swiss, &mut rng).expect("pairs").len(),
            1
        );
    }

    #[test]
    fn the_bye_rotates_to_the_lowest_player_without_one() {
        // Five players, swiss, distinct scores: the order is fixed by points (5 is lowest).
        let mut entrants: Vec<Entrant> = (1..=5).map(|id| entrant(id, 10 - id as i64)).collect();
        let mut rng = PlayRng::seeded(7);
        let pods = pair(entrants.clone(), 2, Method::Swiss, &mut rng).expect("pairs");
        assert_eq!(pods.last(), Some(&vec![5]), "the lowest gets the first bye");
        assert_eq!(pods.len(), 3);

        // 5 has had one: the next lowest without one takes it.
        entrants[4].had_bye = true;
        let pods = pair(entrants.clone(), 2, Method::Swiss, &mut rng).expect("pairs");
        assert_eq!(pods.last(), Some(&vec![4]));

        // Everyone has had one: back to the lowest.
        for e in &mut entrants {
            e.had_bye = true;
        }
        let pods = pair(entrants, 2, Method::Swiss, &mut rng).expect("pairs");
        assert_eq!(pods.last(), Some(&vec![5]));
    }

    #[test]
    fn methods_parse_from_their_slugs() {
        assert_eq!(Method::parse(None), Some(Method::Swiss));
        assert_eq!(Method::parse(Some("swiss")), Some(Method::Swiss));
        assert_eq!(Method::parse(Some(" random ")), Some(Method::Random));
        assert_eq!(Method::parse(Some("dutch")), None);
    }
}
