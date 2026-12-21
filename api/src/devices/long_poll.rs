//! The bounded long poll every device kind's waiting route runs: look, and while the look says
//! "nothing new" wait for a wake-up, looking again at least every [`RECHECK_EVERY`].
//!
//! No database connection is held while waiting — each look is its own pooled query — and every
//! wake-up is armed **before** the look, so a change landing between the look and the wait is
//! never missed. A device unpaired (or swept by a password reset) while it waits gets its
//! kind's `401`: the token is dead.

use std::{sync::Arc, time::Duration};

use tokio::{sync::Notify, time::Instant};

use super::{DeviceKind, extractor::unauthorized, store};
use crate::{error::AppError, state::AppState};

/// How often a waiting poll looks again even without a wake-up — what makes a change made
/// through another instance (or a missed wake) reach the device.
const RECHECK_EVERY: Duration = Duration::from_secs(5);

/// What one look found; the value is the poll's answer either way.
pub enum Look<T> {
    /// Answer now.
    Ready(T),
    /// Nothing new: answer this only once the wait is up.
    Unchanged(T),
}

/// Look until `look` is ready or `wait` is up, for the device `device_id` of `kind`. Woken by
/// the device's own signal (`AppState::device_signals`) and by `also`, a second one the caller
/// waits on (a life counter's game).
pub async fn long_poll<T, Fut>(
    state: &AppState,
    kind: DeviceKind,
    device_id: i32,
    also: Option<Arc<Notify>>,
    wait: Duration,
    mut look: impl FnMut() -> Fut,
) -> Result<T, AppError>
where
    Fut: Future<Output = Result<Look<T>, AppError>>,
{
    let deadline = Instant::now() + wait;
    let device_signal = state.device_signals.handle(device_id);
    // With no second signal this one is simply never notified.
    let also = also.unwrap_or_default();
    loop {
        let device_woken = device_signal.notified();
        tokio::pin!(device_woken);
        device_woken.as_mut().enable();
        let also_woken = also.notified();
        tokio::pin!(also_woken);
        also_woken.as_mut().enable();

        let unchanged = match look().await? {
            Look::Ready(answer) => return Ok(answer),
            Look::Unchanged(answer) => answer,
        };
        let now = Instant::now();
        if now >= deadline {
            return Ok(unchanged);
        }
        let nap = (deadline - now).min(RECHECK_EVERY);
        tokio::select! {
            () = &mut device_woken => {}
            () = &mut also_woken => {}
            () = tokio::time::sleep(nap) => {}
        }
        if !store::exists(&state.db, kind, device_id).await? {
            return Err(unauthorized(kind));
        }
    }
}
