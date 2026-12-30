//! The spend caps in front of the paid services, as errors a person can read. The counters
//! (and why they fail closed) are [`crate::ratelimit`]'s `spend` module.

use crate::{
    error::AppError,
    ratelimit::{SpendCap, SpendCaps, SpendPool, SpendRefusal},
    state::AppState,
};

use super::settings::DailyLimits;

/// Requests a minute one account may make: a person asking again, not a script.
const ASSIST_PER_MINUTE: u32 = 5;
/// Voice clips a minute one account may have transcribed.
const VOICE_PER_MINUTE: u32 = 5;

/// Spend one paid call of `pool` for `user_id`: `429` with `Retry-After` when a cap is used
/// up, `503` when the budget can't be read.
pub(super) async fn charge(
    state: &AppState,
    pool: SpendPool,
    user_id: i32,
    daily: DailyLimits,
) -> Result<(), AppError> {
    let (user_minute, what) = match pool {
        SpendPool::Assist => (ASSIST_PER_MINUTE, "print requests"),
        SpendPool::Voice => (VOICE_PER_MINUTE, "voice requests"),
    };
    let caps = SpendCaps {
        user_minute,
        user_day: daily.per_user,
        total_day: daily.total,
    };
    let (cap, retry_after) = match state.spend.charge(pool, user_id, caps).await {
        Ok(()) => return Ok(()),
        Err(SpendRefusal::Capped { cap, retry_after }) => (cap, retry_after),
        Err(SpendRefusal::Unavailable) => {
            return Err(AppError::ServiceUnavailable(
                "the print assistant is unavailable right now; try again later".to_string(),
            ));
        }
    };
    let message = match cap {
        SpendCap::UserMinute => format!(
            "too many {what} at once; try again in {} seconds",
            retry_after.as_secs()
        ),
        SpendCap::UserDay => format!(
            "you've used all {} of today's {what}; they renew at midnight UTC",
            daily.per_user
        ),
        SpendCap::TotalDay => {
            format!("this site has used all of today's {what}; they renew at midnight UTC")
        }
    };
    Err(AppError::BudgetSpent {
        message,
        retry_after_secs: retry_after.as_secs(),
    })
}
