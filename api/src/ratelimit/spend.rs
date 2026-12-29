//! Spend caps: how many **paid upstream calls** (the print assistant's model runs, its voice
//! transcriptions) one account, and the whole deployment, may cause in a day — plus a short
//! per-minute cap per account.
//!
//! Three deliberate differences from the abuse limiters beside it:
//!
//! * **It fails closed.** A Redis error, or a `REDIS_URL` whose Redis was unreachable at boot,
//!   refuses the call. The other limiters fail open because refusing everyone is worse than a
//!   burst; here every admitted call costs money, and an in-memory fallback would give each
//!   instance its own full allowance.
//! * **It ignores `RATE_LIMIT_ENABLED`.** That switch is about abuse; this is a budget.
//! * **Fixed windows, not GCRA.** "At most N a day" must hold for every calendar (UTC) day; a
//!   bucket that refills while it drains would admit nearly 2N in the first one.
//!
//! All of a call's counters are checked before any is spent, in one step (a mutex, or one Lua
//! script), so a refused call uses nothing up. An admitted call is spent whether or not the
//! upstream then answers. Without Redis the counters live in the process: a restart resets
//! them.

use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const MINUTE: u64 = 60;
const DAY: u64 = 24 * 60 * 60;

/// How long a Redis check may take before the call is refused.
const REDIS_TIMEOUT: Duration = Duration::from_secs(3);

/// Which paid service is being used; each has its own counters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SpendPool {
    /// One print-assistant request (a bounded number of model turns).
    Assist,
    /// One voice clip transcribed.
    Voice,
}

impl SpendPool {
    fn key(self) -> &'static str {
        match self {
            Self::Assist => "assist",
            Self::Voice => "voice",
        }
    }
}

/// The caps a call is held to.
#[derive(Debug, Clone, Copy)]
pub struct SpendCaps {
    pub user_minute: u32,
    pub user_day: u32,
    pub total_day: u32,
}

/// The cap that refused a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SpendCap {
    UserDay,
    TotalDay,
    UserMinute,
}

/// Why a call may not be made. Nothing was spent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpendRefusal {
    /// A cap is used up until its window ends.
    Capped {
        cap: SpendCap,
        retry_after: Duration,
    },
    /// The shared counters can't be read, so the budget can't be known.
    Unavailable,
}

/// Check order (and the Lua script's `KEYS` order): the longest wait is reported first.
const CAPS: [(SpendCap, u64); 3] = [
    (SpendCap::UserDay, DAY),
    (SpendCap::TotalDay, DAY),
    (SpendCap::UserMinute, MINUTE),
];

fn limit_of(caps: SpendCaps, cap: SpendCap) -> u32 {
    match cap {
        SpendCap::UserDay => caps.user_day,
        SpendCap::TotalDay => caps.total_day,
        SpendCap::UserMinute => caps.user_minute,
    }
}

/// KEYS[i] = a counter; ARGV[2i-1] = its cap, ARGV[2i] = its window in seconds. Every counter
/// expires at the end of its window on the Redis server's clock, so the instances share one
/// clock and a key always counts the current window.
/// Returns {0, 0}, or {i, seconds to wait} for the first counter that is used up.
const SPEND_LUA: &str = r#"
local now = tonumber(redis.call('TIME')[1])
for i = 1, #KEYS do
  local used = tonumber(redis.call('GET', KEYS[i]) or '0')
  if used >= tonumber(ARGV[2 * i - 1]) then
    local window = tonumber(ARGV[2 * i])
    return {i, window - now % window}
  end
end
for i = 1, #KEYS do
  local window = tonumber(ARGV[2 * i])
  redis.call('INCR', KEYS[i])
  redis.call('EXPIREAT', KEYS[i], string.format('%.0f', now - now % window + window))
end
return {0, 0}
"#;

static SPEND_SCRIPT: LazyLock<redis::Script> = LazyLock::new(|| redis::Script::new(SPEND_LUA));

/// The counters of the current windows; a counter of a past window reads as zero.
#[derive(Default)]
pub struct Counters {
    /// The day the maps were last pruned for, so they stay as small as a day's callers.
    pruned_day: u64,
    used: HashMap<(SpendPool, SpendCap, i32), (u64, u32)>,
}

impl Counters {
    fn charge(
        &mut self,
        pool: SpendPool,
        user_id: i32,
        caps: SpendCaps,
        now: u64,
    ) -> Result<(), SpendRefusal> {
        let day = now / DAY;
        if self.pruned_day != day {
            self.used.clear();
            self.pruned_day = day;
        }
        let key = |cap| {
            // The deployment-wide counter belongs to no user.
            let owner = if cap == SpendCap::TotalDay {
                0
            } else {
                user_id
            };
            (pool, cap, owner)
        };
        let used = |counters: &Self, cap, window| match counters.used.get(&key(cap)) {
            Some((at, used)) if *at == now / window => *used,
            _ => 0,
        };
        for (cap, window) in CAPS {
            if used(self, cap, window) >= limit_of(caps, cap) {
                return Err(SpendRefusal::Capped {
                    cap,
                    retry_after: Duration::from_secs(window - now % window),
                });
            }
        }
        for (cap, window) in CAPS {
            let next = used(self, cap, window).saturating_add(1);
            self.used.insert(key(cap), (now / window, next));
        }
        Ok(())
    }
}

/// The budget keeper. One per [`crate::state::AppState`].
pub enum SpendLimiter {
    /// No `REDIS_URL`: this process is the whole deployment.
    InMemory(Mutex<Counters>),
    /// Counters shared by every instance.
    Redis(redis::aio::ConnectionManager),
    /// `REDIS_URL` is set but Redis was unreachable at boot: refuse until a restart.
    Unavailable,
}

impl SpendLimiter {
    pub fn new(redis_configured: bool, redis: Option<redis::aio::ConnectionManager>) -> Self {
        match redis {
            Some(conn) => Self::Redis(conn),
            None if redis_configured => Self::Unavailable,
            None => Self::InMemory(Mutex::default()),
        }
    }

    /// Spend one call of `pool` for `user_id`, or say why it may not be made.
    pub async fn charge(
        &self,
        pool: SpendPool,
        user_id: i32,
        caps: SpendCaps,
    ) -> Result<(), SpendRefusal> {
        match self {
            Self::InMemory(counters) => {
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_err(|_| SpendRefusal::Unavailable)?
                    .as_secs();
                counters
                    .lock()
                    .map_err(|_| SpendRefusal::Unavailable)?
                    .charge(pool, user_id, caps, now)
            }
            Self::Redis(conn) => charge_redis(conn, pool, user_id, caps).await,
            Self::Unavailable => Err(SpendRefusal::Unavailable),
        }
    }
}

async fn charge_redis(
    conn: &redis::aio::ConnectionManager,
    pool: SpendPool,
    user_id: i32,
    caps: SpendCaps,
) -> Result<(), SpendRefusal> {
    let mut conn = conn.clone();
    let pool = pool.key();
    let mut call = SPEND_SCRIPT.prepare_invoke();
    for (cap, window) in CAPS {
        // The `{…}` hash tag keeps one pool's counters on one node of a cluster.
        call.key(match cap {
            SpendCap::UserDay => format!("spend:{{{pool}}}:user-day:{user_id}"),
            SpendCap::TotalDay => format!("spend:{{{pool}}}:day"),
            SpendCap::UserMinute => format!("spend:{{{pool}}}:user-minute:{user_id}"),
        });
        call.arg(limit_of(caps, cap)).arg(window);
    }
    let answer: Result<(usize, u64), _> =
        match tokio::time::timeout(REDIS_TIMEOUT, call.invoke_async(&mut conn)).await {
            Ok(answer) => answer,
            Err(_) => {
                tracing::warn!("Redis spend check timed out; refusing the paid call");
                return Err(SpendRefusal::Unavailable);
            }
        };
    match answer {
        Ok((0, _)) => Ok(()),
        Ok((index, wait)) => Err(SpendRefusal::Capped {
            cap: CAPS
                .get(index - 1)
                .map_or(SpendCap::UserDay, |(cap, _)| *cap),
            retry_after: Duration::from_secs(wait.max(1)),
        }),
        Err(err) => {
            tracing::warn!(error = %err, "Redis spend check failed; refusing the paid call");
            Err(SpendRefusal::Unavailable)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAPS_3_5_8: SpendCaps = SpendCaps {
        user_minute: 3,
        user_day: 5,
        total_day: 8,
    };
    /// 40 seconds into a minute, on some day.
    const NOW: u64 = 20_000 * DAY + 100;

    fn capped(cap: SpendCap, secs: u64) -> Result<(), SpendRefusal> {
        Err(SpendRefusal::Capped {
            cap,
            retry_after: Duration::from_secs(secs),
        })
    }

    #[test]
    fn each_cap_holds_and_a_refusal_spends_nothing() {
        let mut counters = Counters::default();
        let mut charge = |user, now| counters.charge(SpendPool::Assist, user, CAPS_3_5_8, now);
        for _ in 0..3 {
            charge(1, NOW).unwrap();
        }
        assert_eq!(charge(1, NOW), capped(SpendCap::UserMinute, 20));
        // The next minute: two more reach the user's day, which three refusals did not touch.
        charge(1, NOW + 20).unwrap();
        charge(1, NOW + 20).unwrap();
        assert_eq!(charge(1, NOW + 20), capped(SpendCap::UserDay, DAY - 120));
        // Another user has their own allowance, until the deployment's is gone.
        for _ in 0..3 {
            charge(2, NOW).unwrap();
        }
        assert_eq!(charge(3, NOW), capped(SpendCap::TotalDay, DAY - 100));
        // A new UTC day starts afresh.
        charge(1, NOW + DAY).unwrap();
    }

    #[test]
    fn the_two_services_have_separate_budgets() {
        let mut counters = Counters::default();
        let caps = SpendCaps {
            user_minute: 1,
            user_day: 1,
            total_day: 1,
        };
        counters.charge(SpendPool::Assist, 1, caps, NOW).unwrap();
        counters.charge(SpendPool::Voice, 1, caps, NOW).unwrap();
        assert!(counters.charge(SpendPool::Voice, 1, caps, NOW).is_err());
    }

    #[tokio::test]
    async fn a_configured_but_unreachable_redis_refuses() {
        let limiter = SpendLimiter::new(true, None);
        assert_eq!(
            limiter.charge(SpendPool::Assist, 1, CAPS_3_5_8).await,
            Err(SpendRefusal::Unavailable)
        );
        let limiter = SpendLimiter::new(false, None);
        assert_eq!(
            limiter.charge(SpendPool::Assist, 1, CAPS_3_5_8).await,
            Ok(())
        );
    }

    // ----- Live Redis (opt-in, like `backend`'s) -----

    async fn live() -> Option<redis::aio::ConnectionManager> {
        let url = std::env::var("TCGLENSE_TEST_REDIS_URL").ok()?;
        Some(crate::ratelimit::connect_redis(&url).await.expect("redis"))
    }

    #[tokio::test]
    #[ignore = "requires a live Redis; set TCGLENSE_TEST_REDIS_URL, run with --ignored"]
    async fn redis_counts_the_user_day() {
        let Some(conn) = live().await else { return };
        let limiter = SpendLimiter::Redis(conn);
        let user = rand::random_range(1_000_000..i32::MAX);
        let caps = SpendCaps {
            user_minute: 100,
            user_day: 2,
            total_day: u32::MAX,
        };
        for _ in 0..2 {
            limiter.charge(SpendPool::Assist, user, caps).await.unwrap();
        }
        let refused = limiter.charge(SpendPool::Assist, user, caps).await;
        assert!(
            matches!(
                refused,
                Err(SpendRefusal::Capped { cap: SpendCap::UserDay, retry_after })
                    if (1..=DAY).contains(&retry_after.as_secs())
            ),
            "{refused:?}"
        );
    }
}
