//! The in-process wake-up behind the device's long poll (`GET …/jobs/next?wait=`).
//!
//! One [`Notify`] per printer that has a poll waiting, held weakly in the map so it goes
//! away with its last waiter. An enqueue (or an unpair or a password reset) on this instance
//! wakes the waiters at once; the poll also re-checks the database on a short period, so a
//! job queued through another instance of a multi-instance deploy is still picked up within
//! that period. No database connection is held while waiting — each check is its own pooled
//! query.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, Weak},
};

use tokio::sync::Notify;

/// Map entries are swept of dead handles once the map is this big.
const SWEEP_THRESHOLD: usize = 256;

#[derive(Default)]
pub struct PrinterSignals {
    waiters: Mutex<HashMap<i32, Weak<Notify>>>,
}

impl PrinterSignals {
    /// The printer's wake-up handle, shared with every other poll waiting on it. Create the
    /// `notified()` future (and `enable` it) **before** checking the queue, so an enqueue
    /// landing between the check and the wait is never missed.
    pub fn handle(&self, printer_id: i32) -> Arc<Notify> {
        let Ok(mut waiters) = self.waiters.lock() else {
            // A poisoned map only costs the instant wake-up; the periodic re-check remains.
            return Arc::new(Notify::new());
        };
        if let Some(live) = waiters.get(&printer_id).and_then(Weak::upgrade) {
            return live;
        }
        if waiters.len() >= SWEEP_THRESHOLD {
            waiters.retain(|_, weak| weak.strong_count() > 0);
        }
        let fresh = Arc::new(Notify::new());
        waiters.insert(printer_id, Arc::downgrade(&fresh));
        fresh
    }

    /// Wake every poll waiting on `printer_id` on this instance (a no-op when none is).
    pub fn wake(&self, printer_id: i32) {
        let live = match self.waiters.lock() {
            Ok(waiters) => waiters.get(&printer_id).and_then(Weak::upgrade),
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
        let signals = Arc::new(PrinterSignals::default());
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

        // Another printer's wake does not reach it.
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
        let signals = PrinterSignals::default();
        let first = signals.handle(1);
        let weak = Arc::downgrade(&first);
        drop(first);
        assert!(weak.upgrade().is_none());
        // Waking with no live waiter is a no-op.
        signals.wake(1);
        let _second = signals.handle(1);
    }
}
