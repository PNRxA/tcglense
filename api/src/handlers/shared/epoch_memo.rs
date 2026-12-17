//! The process-local, epoch-keyed, single-flight memo behind the public catalog statistics:
//! the market trends (`handlers::catalog::trends::cache`), the almanac, the reprint watch, the
//! artist statistics, the commander landscape and the precon catalog stats. Each of those
//! features is a thin configuration of [`EpochMemo`] in its own `cache.rs`, which states
//! **what epoch** it keys on and why; the mechanics shared by all of them live here, once.
//!
//! **An entry answers a read iff its epoch equals the read's and it is younger than the memo's
//! TTL**, measured from its `read_at` — the instant the data behind it was read, taken *before*
//! the computation starts (or, for a value derived from another memoised value, that value's
//! read time — see [`EpochMemo::store`]). The epoch is the feature's signal that the data can
//! have changed (a game's analytics price epoch, a catalog epoch, a precon catalog version);
//! the **TTL is a backstop, deliberately**: an epoch need not move on every instance that
//! serves the memo (the in-process analytics backend's counter is per-process, a failed Redis
//! bump is only logged, some writers move data without moving it), so a value is never served
//! longer than the TTL whatever the epoch says. A degraded epoch (`None`) is just another key —
//! memoised under the TTL, never a per-request recompute, so a cache outage can't turn a
//! public, unauthed read into a whole-catalog scan per hit.
//!
//! **Single-flight per game.** A hit never touches the gate. A miss takes the game's compute
//! gate — an async lock held across the computation — and re-checks the memo under it, so
//! concurrent misses compute once; at most one computation runs per game at a time (every
//! sub-key of a game shares the gate), which bounds the database work a cold burst can cause.
//! A cancelled leader just drops the gate and the next waiter computes instead. A computation
//! error is returned to its caller and never memoised; a computation may also decline to be
//! kept ([`Fresh::keep`]) and is then returned to its own caller only.
//!
//! **Bounded:** one entry per `(game, sub-key)` — replaced, never accumulated, when the epoch
//! moves or it ages out. Games are validated against the registry before they reach a memo,
//! and sub-keys are closed sets.
//!
//! The std mutexes guard only tiny map operations that cannot leave a map inconsistent, so a
//! poisoned lock is recovered (`PoisonError::into_inner`) rather than turned into a panic on a
//! request path.
//!
//! Held per-[`crate::state::AppState`], never in a `static`, because the test suites build
//! many independent states over independent databases in one process.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::error::AppError;

/// One memoised value: valid for `epoch`, and for at most the memo's TTL past `read_at`.
struct Entry<E, T> {
    epoch: E,
    read_at: Instant,
    value: Arc<T>,
}

impl<E: PartialEq, T> Entry<E, T> {
    /// Whether this entry answers a read at `epoch` made at `now`.
    fn answers(&self, epoch: &E, now: Instant, ttl: Duration) -> bool {
        self.epoch == *epoch && now.saturating_duration_since(self.read_at) < ttl
    }
}

/// What a computation hands back to [`EpochMemo::get_or_compute_kept`]: the value, whether the
/// memo may keep it, and a `note` returned to the computing caller alongside it.
pub(crate) struct Fresh<T, M = ()> {
    pub value: T,
    /// `false` = return the value to this caller only; the memo is left as it was.
    pub keep: bool,
    pub note: M,
}

/// A held per-game compute gate ([`EpochMemo::gate`]); dropping it releases the gate.
#[must_use = "the gate is released when the guard drops"]
pub(crate) struct GateGuard {
    _held: tokio::sync::OwnedMutexGuard<()>,
}

/// An epoch-keyed, single-flight memo: per `(game, sub-key)` one value of type `T`, valid for
/// one epoch `E` within `ttl`. `S` is an optional sub-key under the game (`()` when a game has
/// one value).
pub(crate) struct EpochMemo<E, T, S = ()> {
    ttl: Duration,
    /// Per game, its sub-keys' entries — nested so a hit borrows the game name (no key
    /// allocation on the hit path).
    entries: Mutex<HashMap<String, HashMap<S, Entry<E, T>>>>,
    /// One async compute gate per game, shared by all its sub-keys.
    gates: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl<E, T, S> EpochMemo<E, T, S>
where
    E: PartialEq,
    S: Eq + Hash + Clone,
{
    /// An empty memo whose entries answer for at most `ttl` past their read time.
    pub(crate) fn new(ttl: Duration) -> Self {
        Self {
            ttl,
            entries: Mutex::new(HashMap::new()),
            gates: Mutex::new(HashMap::new()),
        }
    }

    /// The value memoised for `(game, sub)` at `epoch`, with when it was read — if one answers
    /// a read made now.
    pub(crate) fn hit(&self, game: &str, sub: &S, epoch: &E) -> Option<(Arc<T>, Instant)> {
        self.hit_at(game, sub, epoch, Instant::now())
    }

    /// [`Self::hit`] for a read made at `now`.
    pub(crate) fn hit_at(
        &self,
        game: &str,
        sub: &S,
        epoch: &E,
        now: Instant,
    ) -> Option<(Arc<T>, Instant)> {
        let entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        entries
            .get(game)
            .and_then(|subs| subs.get(sub))
            .filter(|entry| entry.answers(epoch, now, self.ttl))
            .map(|entry| (entry.value.clone(), entry.read_at))
    }

    /// Take `game`'s compute gate, waiting while another computation of the game holds it.
    /// Re-check [`Self::hit`] once it is held: a leader may have stored while this queued.
    pub(crate) async fn gate(&self, game: &str) -> GateGuard {
        let gate = {
            let mut gates = self.gates.lock().unwrap_or_else(PoisonError::into_inner);
            gates.entry(game.to_string()).or_default().clone()
        };
        GateGuard {
            _held: gate.lock_owned().await,
        }
    }

    /// Keep `value` for `(game, sub)` at `epoch`, read at `read_at` — it ages out `ttl` past
    /// that instant, not past this call. Replaces the key's previous entry.
    pub(crate) fn store(&self, game: &str, sub: S, epoch: E, read_at: Instant, value: Arc<T>) {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(game.to_string())
            .or_default()
            .insert(
                sub,
                Entry {
                    epoch,
                    read_at,
                    value,
                },
            );
    }

    /// The value for `(game, sub)` at `epoch`, from the memo or computed now (at most once
    /// across concurrent callers of the same game) and kept iff the computation says so
    /// ([`Fresh::keep`]). The note is `Some` only when this call computed.
    pub(crate) async fn get_or_compute_kept<M, F, Fut>(
        &self,
        game: &str,
        sub: S,
        epoch: E,
        compute: F,
    ) -> Result<(Arc<T>, Option<M>), AppError>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<Fresh<T, M>, AppError>>,
    {
        if let Some((value, _)) = self.hit(game, &sub, &epoch) {
            return Ok((value, None));
        }
        let _gate = self.gate(game).await;
        if let Some((value, _)) = self.hit(game, &sub, &epoch) {
            return Ok((value, None));
        }
        let read_at = Instant::now();
        let fresh = compute().await?;
        let value = Arc::new(fresh.value);
        if fresh.keep {
            self.store(game, sub, epoch, read_at, value.clone());
        }
        Ok((value, Some(fresh.note)))
    }

    /// How many entries the memo holds, across every game and sub-key.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .map(HashMap::len)
            .sum()
    }

    /// The TTL the memo was built with.
    #[cfg(test)]
    pub(crate) fn ttl(&self) -> Duration {
        self.ttl
    }
}

impl<E: PartialEq, T> EpochMemo<E, T> {
    /// `game`'s value at `epoch`, from the memo or computed now (at most once across concurrent
    /// callers of the same game) and always kept.
    pub(crate) async fn get_or_compute<F, Fut>(
        &self,
        game: &str,
        epoch: E,
        compute: F,
    ) -> Result<Arc<T>, AppError>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<T, AppError>>,
    {
        let (value, _) = self
            .get_or_compute_kept(game, (), epoch, || async {
                Ok(Fresh {
                    value: compute().await?,
                    keep: true,
                    note: (),
                })
            })
            .await?;
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    const TTL: Duration = Duration::from_secs(3600);

    fn memo() -> EpochMemo<Option<i64>, Vec<u8>> {
        EpochMemo::new(TTL)
    }

    #[test]
    fn an_entry_answers_its_own_epoch_only_within_the_ttl() {
        let now = Instant::now();
        let entry = Entry {
            epoch: Some(3),
            read_at: now,
            value: Arc::new(()),
        };
        assert!(entry.answers(&Some(3), now, TTL));
        assert!(entry.answers(&Some(3), now + TTL / 2, TTL));
        assert!(!entry.answers(&Some(4), now, TTL), "a bumped epoch");
        assert!(
            !entry.answers(&None, now, TTL),
            "a degraded epoch is its own key"
        );
        assert!(!entry.answers(&Some(3), now + TTL, TTL), "the TTL backstop");
        // A read stamped before the entry's read time (taken on another thread) is age zero.
        let later = Entry {
            epoch: Some(3),
            read_at: now + Duration::from_secs(1),
            value: Arc::new(()),
        };
        assert!(later.answers(&Some(3), now, TTL));
    }

    #[test]
    fn a_stored_entry_ages_out_from_its_read_time_not_from_when_it_was_stored() {
        let memo = memo();
        let read_at = Instant::now();
        memo.store("mtg", (), Some(1), read_at, Arc::new(vec![1]));
        let almost = read_at + TTL - Duration::from_millis(1);
        assert!(memo.hit_at("mtg", &(), &Some(1), almost).is_some());
        assert_eq!(
            memo.hit_at("mtg", &(), &Some(1), almost).unwrap().1,
            read_at
        );
        assert!(memo.hit_at("mtg", &(), &Some(1), read_at + TTL).is_none());
    }

    #[tokio::test]
    async fn read_at_is_taken_before_the_computation_starts() {
        let memo = memo();
        let mut started = None;
        memo.get_or_compute("mtg", Some(1), || {
            started = Some(Instant::now());
            async { Ok(vec![1]) }
        })
        .await
        .unwrap();
        let (_, read_at) = memo.hit("mtg", &(), &Some(1)).unwrap();
        assert!(read_at <= started.unwrap());
    }

    #[tokio::test]
    async fn a_zero_ttl_never_answers() {
        let memo: EpochMemo<Option<i64>, Vec<u8>> = EpochMemo::new(Duration::ZERO);
        let calls = AtomicUsize::new(0);
        for _ in 0..2 {
            memo.get_or_compute("mtg", Some(1), || {
                calls.fetch_add(1, Ordering::SeqCst);
                async { Ok(vec![1]) }
            })
            .await
            .unwrap();
        }
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn reused_within_an_epoch_and_replaced_when_it_moves() {
        let memo = memo();
        let calls = AtomicUsize::new(0);
        let compute = |tag: u8| {
            calls.fetch_add(1, Ordering::SeqCst);
            async move { Ok(vec![tag]) }
        };
        let first = memo.get_or_compute("mtg", Some(1), || compute(1)).await;
        let again = memo.get_or_compute("mtg", Some(1), || compute(2)).await;
        assert_eq!(*first.unwrap(), [1]);
        assert_eq!(*again.unwrap(), [1], "same epoch: the memo");
        let bumped = memo.get_or_compute("mtg", Some(2), || compute(3)).await;
        assert_eq!(*bumped.unwrap(), [3]);
        // A degraded epoch is its own key, memoised under the TTL like any other.
        let degraded = memo.get_or_compute("mtg", None, || compute(4)).await;
        let degraded_again = memo.get_or_compute("mtg", None, || compute(5)).await;
        assert_eq!(*degraded.unwrap(), [4]);
        assert_eq!(*degraded_again.unwrap(), [4]);
        assert_eq!(calls.load(Ordering::SeqCst), 3);
        assert_eq!(memo.len(), 1, "one entry per game, replaced");

        memo.get_or_compute("pkm", None, || compute(6))
            .await
            .unwrap();
        assert_eq!(memo.len(), 2, "games are separate entries");
    }

    #[tokio::test]
    async fn an_error_is_returned_and_never_memoised() {
        let memo = memo();
        let failed = memo
            .get_or_compute("mtg", Some(1), || async {
                Err(AppError::Internal("db down".into()))
            })
            .await;
        assert!(failed.is_err());
        assert_eq!(memo.len(), 0);
        let next = memo
            .get_or_compute("mtg", Some(1), || async { Ok(vec![2]) })
            .await
            .unwrap();
        assert_eq!(*next, [2], "the next call computes");
    }

    #[tokio::test]
    async fn concurrent_misses_compute_once() {
        let memo = Arc::new(memo());
        let calls = Arc::new(AtomicUsize::new(0));
        let mut handles = Vec::new();
        for _ in 0..8 {
            let (memo, calls) = (memo.clone(), calls.clone());
            handles.push(tokio::spawn(async move {
                memo.get_or_compute("mtg", Some(1), || async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    tokio::task::yield_now().await;
                    Ok(vec![9])
                })
                .await
                .unwrap()
            }));
        }
        for handle in handles {
            assert_eq!(*handle.await.unwrap(), [9]);
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1, "single-flight");
    }

    #[tokio::test]
    async fn a_cancelled_leader_lets_the_next_waiter_compute() {
        let memo = Arc::new(memo());
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let leader = {
            let memo = memo.clone();
            tokio::spawn(async move {
                memo.get_or_compute("mtg", Some(1), || async move {
                    let _ = started_tx.send(());
                    std::future::pending::<Result<Vec<u8>, AppError>>().await
                })
                .await
            })
        };
        started_rx.await.unwrap();
        // Queues on the gate the leader holds.
        let waiter = {
            let memo = memo.clone();
            tokio::spawn(async move {
                memo.get_or_compute("mtg", Some(1), || async { Ok(vec![2]) })
                    .await
            })
        };
        tokio::task::yield_now().await;
        leader.abort();
        let answered = tokio::time::timeout(Duration::from_secs(5), waiter)
            .await
            .expect("the waiter is not stuck behind a cancelled leader")
            .unwrap()
            .unwrap();
        assert_eq!(*answered, [2]);
    }

    #[tokio::test]
    async fn a_result_not_kept_is_returned_but_leaves_the_memo_as_it_was() {
        let memo = memo();
        memo.get_or_compute("mtg", Some(1), || async { Ok(vec![1]) })
            .await
            .unwrap();
        let (value, note) = memo
            .get_or_compute_kept("mtg", (), Some(2), || async {
                Ok(Fresh {
                    value: vec![2],
                    keep: false,
                    note: "fresh",
                })
            })
            .await
            .unwrap();
        assert_eq!((*value).clone(), [2]);
        assert_eq!(
            note,
            Some("fresh"),
            "a computation's note reaches its caller"
        );
        assert!(memo.hit("mtg", &(), &Some(2)).is_none(), "not kept");
        assert!(
            memo.hit("mtg", &(), &Some(1)).is_some(),
            "the old entry stays"
        );

        let (_, note) = memo
            .get_or_compute_kept("mtg", (), Some(1), || async {
                Ok(Fresh {
                    value: vec![3],
                    keep: true,
                    note: "unused",
                })
            })
            .await
            .unwrap();
        assert_eq!(note, None, "a hit carries no note");
    }

    #[tokio::test]
    async fn sub_keys_of_a_game_are_separate_entries_sharing_one_gate() {
        let memo: EpochMemo<Option<i64>, Vec<u8>, u8> = EpochMemo::new(TTL);
        let keep = |tag: u8| async move {
            Ok(Fresh {
                value: vec![tag],
                keep: true,
                note: (),
            })
        };
        memo.get_or_compute_kept("mtg", 1, Some(1), || keep(1))
            .await
            .unwrap();
        let (two, _) = memo
            .get_or_compute_kept("mtg", 2, Some(1), || keep(2))
            .await
            .unwrap();
        assert_eq!(*two, [2], "another sub-key is its own entry");
        assert_eq!(memo.len(), 2);

        // While the game's gate is held, no sub-key of it can compute; another game can.
        let held = memo.gate("mtg").await;
        let blocked = tokio::time::timeout(
            Duration::from_millis(50),
            memo.get_or_compute_kept("mtg", 3, Some(1), || keep(3)),
        )
        .await;
        assert!(blocked.is_err(), "sub-key 3 queued on the game's gate");
        // A hit never touches the gate: a stored sub-key answers while it is held.
        let (hit, note) = tokio::time::timeout(
            Duration::from_millis(50),
            memo.get_or_compute_kept("mtg", 1, Some(1), || keep(99)),
        )
        .await
        .expect("a hit does not queue on the gate")
        .unwrap();
        assert_eq!(*hit, [1]);
        assert!(note.is_none(), "answered from the memo");
        let other = tokio::time::timeout(
            Duration::from_millis(50),
            memo.get_or_compute_kept("pkm", 3, Some(1), || keep(3)),
        )
        .await;
        assert!(other.is_ok(), "another game has its own gate");
        drop(held);
        memo.get_or_compute_kept("mtg", 3, Some(1), || keep(3))
            .await
            .unwrap();
        assert_eq!(memo.len(), 4);
    }
}
