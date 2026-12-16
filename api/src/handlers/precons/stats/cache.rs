//! The precon catalog stats' process-local memo: one serialized body per game, shared by every
//! visitor until the data it was folded from can have changed — the market trends' memo
//! (`handlers::catalog::trends::cache`) and the "what can I build" catalog memo
//! (`handlers::collection::buildable::catalog`) restated for one body per game.
//!
//! **Keyed on two things, both cheap to read per request:** the game's analytics **price
//! epoch** (every pass that writes card prices — and so `precon_decks.price_cents`, refolded in
//! the same tick — bumps it when it finishes) and the precon catalog's **version**
//! (`MAX(precon_decks.id)`, which moves with every wholesale rebuild). Either moving recomputes.
//!
//! **[`BODY_TTL`] stays as a backstop**, for the trends' reasons: the in-process epoch moves only
//! on the instance that ran the pass, a failed Redis bump is only logged, and MSRP edits ride
//! the products sweep. A degraded backend (`None` epoch) keys on the version + TTL alone —
//! never a per-request recompute of a public, unauthed read.
//!
//! **Single-flight per game**: a miss takes the game's async gate and re-checks under it, so a
//! cold burst computes once; a hit never touches the gate; a cancelled leader drops it; an
//! error is returned and never memoised. Only a [`Snapshot::Keyed`] body — one whose fold saw
//! the catalog version the key names before and after it — is kept. A body consistent with a
//! later version ([`Snapshot::Moved`]) is served but not kept under a key it doesn't answer; a
//! torn one ([`Snapshot::Torn`]: the version moved under the fold itself) is served to its own
//! request only, and the caller marks it `no-store` ([`Served::shareable`] is `false`).
//!
//! Bounded: one body per registered game. Held per-[`crate::state::AppState`] because the test
//! suites build many independent states in one process.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::analytics_cache::BODY_TTL;
use crate::error::AppError;

/// How a computed body relates to the precon catalog version it was read under.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Snapshot {
    /// The version the key names held across the whole fold: memoised, shareable.
    Keyed,
    /// A later version held across the whole fold: consistent, so shareable, but not the key's,
    /// so not memoised.
    Moved,
    /// The version moved while the fold read: possibly a mix of two rebuilds. Served to its own
    /// request with no shared caching, never memoised.
    Torn,
}

/// What a computation hands back: the body, and how consistent its reads were.
pub(super) struct Computed {
    pub body: Vec<u8>,
    pub snapshot: Snapshot,
}

/// A body as the cache answers it, and whether a shared cache may hold it.
#[derive(Debug)]
pub(super) struct Served {
    pub body: Arc<Vec<u8>>,
    /// `false` only for a [`Snapshot::Torn`] computation.
    pub shareable: bool,
}

impl Served {
    fn memo(body: Arc<Vec<u8>>) -> Self {
        Self {
            body,
            shareable: true,
        }
    }
}

/// The memo key a read is answered under.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Key {
    pub epoch: Option<i64>,
    pub version: Option<i32>,
}

struct Memo {
    key: Key,
    computed_at: Instant,
    body: Arc<Vec<u8>>,
}

impl Memo {
    fn answers(&self, key: Key, now: Instant) -> bool {
        self.key == key && now.saturating_duration_since(self.computed_at) < BODY_TTL
    }
}

/// The memo handle held in [`crate::state::AppState`].
#[derive(Default)]
pub struct PreconStatsCache {
    entries: Mutex<HashMap<String, Memo>>,
    gates: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl PreconStatsCache {
    fn hit(&self, game: &str, key: Key) -> Option<Arc<Vec<u8>>> {
        let entries = self.entries.lock().expect("precon stats memo mutex");
        entries
            .get(game)
            .filter(|memo| memo.answers(key, Instant::now()))
            .map(|memo| memo.body.clone())
    }

    /// The body for `game` under `key`, from the memo or computed now (at most once across
    /// concurrent callers of the same game).
    pub(super) async fn get_or_compute<F, Fut>(
        &self,
        game: &str,
        key: Key,
        compute: F,
    ) -> Result<Served, AppError>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<Computed, AppError>>,
    {
        if let Some(body) = self.hit(game, key) {
            return Ok(Served::memo(body));
        }
        let gate = {
            let mut gates = self.gates.lock().expect("precon stats gates mutex");
            gates.entry(game.to_string()).or_default().clone()
        };
        let _held = gate.lock().await;
        if let Some(body) = self.hit(game, key) {
            return Ok(Served::memo(body));
        }
        let computed_at = Instant::now();
        let computed = compute().await?;
        let body = Arc::new(computed.body);
        if computed.snapshot == Snapshot::Keyed {
            self.entries
                .lock()
                .expect("precon stats memo mutex")
                .insert(
                    game.to_string(),
                    Memo {
                        key,
                        computed_at,
                        body: body.clone(),
                    },
                );
        }
        Ok(Served {
            body,
            shareable: computed.snapshot != Snapshot::Torn,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    fn key(epoch: Option<i64>, version: Option<i32>) -> Key {
        Key { epoch, version }
    }

    fn computed(tag: u8, snapshot: Snapshot) -> Result<Computed, AppError> {
        Ok(Computed {
            body: vec![tag],
            snapshot,
        })
    }

    fn body(served: Served) -> Vec<u8> {
        served.body.to_vec()
    }

    #[test]
    fn a_memo_answers_its_own_key_only_within_the_body_ttl() {
        let now = Instant::now();
        let memo = Memo {
            key: key(Some(3), Some(7)),
            computed_at: now,
            body: Arc::new(vec![]),
        };
        assert!(memo.answers(key(Some(3), Some(7)), now + BODY_TTL / 2));
        assert!(!memo.answers(key(Some(4), Some(7)), now), "a price bump");
        assert!(!memo.answers(key(Some(3), Some(8)), now), "a rebuild");
        assert!(!memo.answers(key(None, Some(7)), now));
        assert!(
            !memo.answers(key(Some(3), Some(7)), now + BODY_TTL),
            "the TTL backstop"
        );
    }

    #[tokio::test]
    async fn reused_within_a_key_recomputed_on_a_move_and_only_keyed_bodies_are_memoised() {
        let cache = PreconStatsCache::default();
        let calls = AtomicUsize::new(0);
        let run = |tag: u8, snapshot: Snapshot| {
            calls.fetch_add(1, Ordering::SeqCst);
            async move { computed(tag, snapshot) }
        };
        let k = key(Some(1), Some(10));
        let first = cache
            .get_or_compute("mtg", k, || run(1, Snapshot::Keyed))
            .await
            .unwrap();
        assert!(first.shareable);
        assert_eq!(body(first), [1]);
        let hit = cache
            .get_or_compute("mtg", k, || run(2, Snapshot::Keyed))
            .await
            .unwrap();
        assert!(hit.shareable, "a memo hit is always a keyed body");
        assert_eq!(body(hit), [1]);
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // A body consistent with a later version: shareable, but not kept under this key.
        let moved = key(Some(1), Some(11));
        let later = cache
            .get_or_compute("mtg", moved, || run(3, Snapshot::Moved))
            .await
            .unwrap();
        assert!(later.shareable);
        assert_eq!(body(later), [3]);
        // Not kept: the next read computes again.
        assert_eq!(
            body(
                cache
                    .get_or_compute("mtg", moved, || run(4, Snapshot::Keyed))
                    .await
                    .unwrap()
            ),
            [4]
        );
        assert_eq!(calls.load(Ordering::SeqCst), 3);
        assert_eq!(
            body(
                cache
                    .get_or_compute("mtg", moved, || run(5, Snapshot::Keyed))
                    .await
                    .unwrap()
            ),
            [4]
        );
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn a_torn_body_is_served_unshareable_and_never_memoised() {
        let cache = PreconStatsCache::default();
        let k = key(Some(1), Some(10));
        let torn = cache
            .get_or_compute("mtg", k, || async { computed(7, Snapshot::Torn) })
            .await
            .unwrap();
        assert!(!torn.shareable, "the caller must mark it no-store");
        assert_eq!(body(torn), [7]);
        assert!(cache.entries.lock().unwrap().is_empty(), "kept nothing");
        // The next read computes afresh.
        let next = cache
            .get_or_compute("mtg", k, || async { computed(8, Snapshot::Keyed) })
            .await
            .unwrap();
        assert!(next.shareable);
        assert_eq!(body(next), [8]);
    }

    #[tokio::test]
    async fn concurrent_misses_compute_once_and_errors_are_not_memoised() {
        let cache = Arc::new(PreconStatsCache::default());
        let failed = cache
            .get_or_compute("mtg", key(None, None), || async {
                Err(AppError::Internal("boom".into()))
            })
            .await;
        assert!(failed.is_err());
        assert!(cache.entries.lock().unwrap().is_empty());

        let calls = Arc::new(AtomicUsize::new(0));
        let mut handles = Vec::new();
        for _ in 0..8 {
            let (cache, calls) = (cache.clone(), calls.clone());
            handles.push(tokio::spawn(async move {
                cache
                    .get_or_compute("mtg", key(None, None), || async move {
                        calls.fetch_add(1, Ordering::SeqCst);
                        tokio::task::yield_now().await;
                        computed(9, Snapshot::Keyed)
                    })
                    .await
                    .unwrap()
            }));
        }
        for handle in handles {
            assert_eq!(body(handle.await.unwrap()), [9]);
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1, "single-flight");
    }
}
