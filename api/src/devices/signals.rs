//! The in-process wake-ups behind the devices' long polls (a printer's `jobs/next?wait=`, a
//! life counter's `games/{id}?wait=`, a card display's `state?wait=`) — [`super::long_poll`].
//!
//! One [`Notify`] per key that has a poll waiting, held weakly in the map so it goes away
//! with its last waiter. `AppState` holds two maps: `device_signals`, keyed by **device id**
//! (an enqueue wakes a printer's poll, a card sent or cleared a display's; an unpair or a
//! password reset any kind's), and
//! `life_signals`, keyed by **life session id** (every life core that changes what a device
//! shows wakes it after its commit). A wake on this instance ends the waiters at once; every
//! poll also re-checks the database on a short period, so a change made through another
//! instance of a multi-instance deploy is still picked up within that period. No database
//! connection is held while waiting — each check is its own pooled query.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, Weak},
};

use tokio::sync::Notify;

/// Map entries are swept of dead handles once the map is this big.
const SWEEP_THRESHOLD: usize = 256;

#[derive(Default)]
pub struct Signals {
    waiters: Mutex<HashMap<i32, Weak<Notify>>>,
}

impl Signals {
    /// The key's wake-up handle, shared with every other poll waiting on it. Create the
    /// `notified()` future (and `enable` it) **before** checking the database, so a change
    /// landing between the check and the wait is never missed.
    pub fn handle(&self, key: i32) -> Arc<Notify> {
        let Ok(mut waiters) = self.waiters.lock() else {
            // A poisoned map only costs the instant wake-up; the periodic re-check remains.
            return Arc::new(Notify::new());
        };
        if let Some(live) = waiters.get(&key).and_then(Weak::upgrade) {
            return live;
        }
        if waiters.len() >= SWEEP_THRESHOLD {
            waiters.retain(|_, weak| weak.strong_count() > 0);
        }
        let fresh = Arc::new(Notify::new());
        waiters.insert(key, Arc::downgrade(&fresh));
        fresh
    }

    /// Wake every poll waiting on `key` on this instance (a no-op when none is).
    pub fn wake(&self, key: i32) {
        let live = match self.waiters.lock() {
            Ok(waiters) => waiters.get(&key).and_then(Weak::upgrade),
            Err(_) => None,
        };
        if let Some(notify) = live {
            notify.notify_waiters();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn a_wake_reaches_an_enabled_waiter_and_handles_are_shared() {
        let signals = Arc::new(Signals::default());
        let a = signals.handle(7);
        let b = signals.handle(7);
        assert!(Arc::ptr_eq(&a, &b));

        let notified = a.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        signals.wake(7);
        tokio::time::timeout(Duration::from_secs(1), notified)
            .await
            .expect("woken");

        // Another key's wake does not reach it.
        let other = signals.handle(8);
        let notified = other.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        signals.wake(7);
        assert!(
            tokio::time::timeout(Duration::from_millis(50), notified)
                .await
                .is_err()
        );
    }

    #[test]
    fn a_dropped_handle_is_replaced() {
        let signals = Signals::default();
        let first = signals.handle(1);
        let weak = Arc::downgrade(&first);
        drop(first);
        assert!(weak.upgrade().is_none());
        // Waking with no live waiter is a no-op.
        signals.wake(1);
        let _second = signals.handle(1);
    }
}
