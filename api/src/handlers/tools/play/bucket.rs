//! The table's move meter: a simple GCRA-ish token bucket — [`FRAME_RATE`] a second, bursts of
//! [`FRAME_BURST`] — that every actor at the table is held to, whatever it arrives over.
//!
//! A socket gets one per connection (`ws.rs`, over every inbound frame); an **assistant seat**,
//! which has no socket and acts through MCP calls the HTTP limiters charge once per call
//! however many moves the call makes, gets one per seat on the live room
//! (`registry::Room`), spent one token per move of a batch, all or nothing
//! (`registry::batch`). So a batch saves an assistant round trips, never rate: it can move no
//! faster than a browser can.
//!
//! Not the shared `governor` limiter: that one is keyed by IP or user and lives across
//! requests, whereas this is a property of one socket (or one seat's live room) and dies with
//! it. Timed on tokio's clock, so a paused-clock test measures it exactly (outside a test it is
//! the system's monotonic clock).

use tokio::time::Instant;

/// Sustained **frames** (or assistant moves) per second one connection (or assistant seat)
/// may send, and the burst it may spend at once (a fast sequence of taps during a combat step
/// is legitimate; a script is not).
pub(crate) const FRAME_RATE: f64 = 20.0;
pub(crate) const FRAME_BURST: f64 = 40.0;

#[derive(Debug)]
pub(crate) struct TokenBucket {
    rate: f64,
    burst: f64,
    tokens: f64,
    last: Instant,
}

impl TokenBucket {
    pub(crate) fn new(rate: f64, burst: f64) -> Self {
        TokenBucket {
            rate,
            burst,
            tokens: burst,
            last: Instant::now(),
        }
    }

    /// The table's own meter: [`FRAME_RATE`] / s, burst [`FRAME_BURST`].
    pub(crate) fn for_the_table() -> Self {
        TokenBucket::new(FRAME_RATE, FRAME_BURST)
    }

    /// Spend one token, refilling first. `false` when the bucket is empty.
    pub(crate) fn take(&mut self) -> bool {
        self.take_n(1)
    }

    /// Spend `n` tokens at once, refilling first — all of them or none: `false` (and nothing
    /// spent) when the bucket can't cover the whole of `n`.
    pub(crate) fn take_n(&mut self, n: usize) -> bool {
        let now = Instant::now();
        let elapsed = now.duration_since(self.last).as_secs_f64();
        self.last = now;
        self.tokens = (self.tokens + elapsed * self.rate).min(self.burst);
        let n = n as f64;
        if self.tokens >= n {
            self.tokens -= n;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn the_bucket_allows_a_burst_then_refills_at_the_rate() {
        let mut bucket = TokenBucket::for_the_table();
        for i in 0..40 {
            assert!(bucket.take(), "action {i} is within the burst");
        }
        assert!(!bucket.take(), "the 41st in the same instant is refused");
        // Rewinding the clock stands in for time passing: half a second at 20/s is 10 tokens.
        bucket.last -= Duration::from_millis(500);
        for i in 0..10 {
            assert!(bucket.take(), "refilled token {i}");
        }
        assert!(!bucket.take(), "and no more than the refill");
    }

    #[test]
    fn several_at_once_are_all_or_nothing() {
        let mut bucket = TokenBucket::for_the_table();
        assert!(bucket.take_n(20));
        assert!(bucket.take_n(20));
        // None left: a batch it can't cover spends nothing…
        assert!(!bucket.take_n(5));
        bucket.last -= Duration::from_millis(200);
        // …so the 4 tokens refilled are all still there.
        assert!(!bucket.take_n(5));
        assert!(bucket.take_n(4));
    }
}
