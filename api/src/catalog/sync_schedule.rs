//! When the card-sync tick runs next: pure scheduling over an explicit `now`
//! ([`crate::tasks`] owns the sleeping, the leader lock and the tick itself).
//!
//! Every schedule counts from a tick's **start**. Counting from its completion moved each
//! tick later by the previous one's duration (about an hour a day in production), which
//! walked the sync's load round the clock. Two postures:
//!
//! - **Start-anchored** (`SYNC_TIME_UTC` unset): the last completed tick's start plus the
//!   interval. Each instance keeps whatever hour it first synced at.
//! - **Fixed slots** (`SYNC_TIME_UTC=HH:MM`): that time of day, plus every interval after it
//!   when the interval is below 24 hours. A slot no completed tick started at or after is
//!   caught up at boot; a late attempt never moves the slots that follow.

use std::time::Duration;

use chrono::{NaiveTime, TimeDelta, Timelike, Utc};
use sea_orm::prelude::DateTimeUtc;

use super::ingest_state::initial_delay;

/// How far ahead of its slot a tick may wake and still count as that slot's tick. A sleep
/// runs on the monotonic clock while slots are wall-clock times, so a correction during a
/// day-long sleep can wake the loop a little early; without this the slot would still lie
/// ahead when the tick finished, and run a second time.
const EARLY_WAKE_TOLERANCE: TimeDelta = TimeDelta::minutes(5);

/// The least time left between a tick that outlasted its interval and the next one, so an
/// interval shorter than the work can't make the sync run back to back.
const MIN_GAP_AFTER_OVERLONG_TICK: Duration = Duration::from_secs(15 * 60);

/// A planned attempt: how long to sleep, and the wall-clock instant that sleep aims at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PlannedTick {
    pub(crate) delay: Duration,
    at: DateTimeUtc,
}

impl PlannedTick {
    /// An attempt `delay` from `now` — also how a failed or lock-skipped tick is retried.
    pub(crate) fn after(delay: Duration, now: DateTimeUtc) -> Self {
        let at = TimeDelta::from_std(delay)
            .ok()
            .and_then(|delay| now.checked_add_signed(delay))
            .unwrap_or(now);
        Self { delay, at }
    }

    fn at(at: DateTimeUtc, now: DateTimeUtc) -> Self {
        let delay = (at - now).to_std().unwrap_or(Duration::ZERO);
        Self { delay, at }
    }

    /// The start to record for the attempt now beginning: the clock, but no earlier than the
    /// planned instant when the loop woke slightly ahead of it ([`EARLY_WAKE_TOLERANCE`]). A
    /// larger disagreement is a clock that was set back, where the clock is the better answer.
    pub(crate) fn started_at(&self, now: DateTimeUtc) -> DateTimeUtc {
        not_before(self.at, now)
    }
}

/// `planned` if it lies ahead of `now` by no more than [`EARLY_WAKE_TOLERANCE`], else `now`.
fn not_before(planned: DateTimeUtc, now: DateTimeUtc) -> DateTimeUtc {
    if planned > now && planned - now <= EARLY_WAKE_TOLERANCE {
        planned
    } else {
        now
    }
}

/// The card sync's cadence, from `SYNC_INTERVAL_HOURS` and `SYNC_TIME_UTC`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SyncSchedule {
    interval_hours: u64,
    /// `None` = start-anchored. `Config` only lets a time through with an interval that
    /// divides 24 hours, so the slots fall at the same times every day.
    time_utc: Option<NaiveTime>,
}

impl SyncSchedule {
    pub(crate) fn new(interval_hours: u64, time_utc: Option<NaiveTime>) -> Self {
        Self {
            interval_hours,
            time_utc: time_utc.filter(|_| interval_hours > 0),
        }
    }

    /// `SYNC_INTERVAL_HOURS=0`: one pass at boot and no schedule at all.
    pub(crate) fn startup_only(&self) -> bool {
        self.interval_hours == 0
    }

    /// The first attempt after a boot, given when the last completed tick started: at once
    /// if one is owed, else at the next due time.
    pub(crate) fn first_tick(
        &self,
        last_start: Option<DateTimeUtc>,
        now: DateTimeUtc,
    ) -> PlannedTick {
        let Some(time) = self.time_utc else {
            return PlannedTick::after(initial_delay(last_start, self.interval_hours, now), now);
        };
        match last_start {
            Some(last) if last >= self.latest_slot(time, now) => {
                // `last` can be just ahead of the clock if that tick woke early: its slot is
                // done. Any other future stamp is clock skew and waits for the next slot.
                PlannedTick::at(self.next_slot(time, not_before(last, now)), now)
            }
            _ => PlannedTick::after(Duration::ZERO, now),
        }
    }

    /// The attempt that follows a tick which started at `started` and has just completed.
    /// Slots that passed while it ran are dropped, not caught up: its data is fresher than
    /// they asked for.
    pub(crate) fn after_completed(&self, started: DateTimeUtc, now: DateTimeUtc) -> PlannedTick {
        let due = initial_delay(Some(started), self.interval_hours, now);
        let gap = if due.is_zero() {
            MIN_GAP_AFTER_OVERLONG_TICK
        } else {
            Duration::ZERO
        };
        match self.time_utc {
            None => PlannedTick::after(due.max(gap), now),
            Some(time) => {
                let earliest = PlannedTick::after(gap, not_before(started, now)).at;
                PlannedTick::at(self.next_slot(time, earliest), now)
            }
        }
    }

    /// The newest slot at or before `at`.
    fn latest_slot(&self, time: NaiveTime, at: DateTimeUtc) -> DateTimeUtc {
        let every = self.slot_seconds();
        let offset = i64::from(time.num_seconds_from_midnight()) % every;
        // Days are a whole number of intervals, so counting from the epoch lands on the same
        // times every day.
        let slot = (at.timestamp() - offset).div_euclid(every) * every + offset;
        chrono::DateTime::<Utc>::from_timestamp(slot, 0).unwrap_or(at)
    }

    /// The oldest slot strictly after `after`.
    fn next_slot(&self, time: NaiveTime, after: DateTimeUtc) -> DateTimeUtc {
        self.latest_slot(time, after) + TimeDelta::seconds(self.slot_seconds())
    }

    /// Seconds between slots. Clamped to a day, which `Config` already guarantees.
    fn slot_seconds(&self) -> i64 {
        i64::try_from(self.interval_hours.clamp(1, 24)).unwrap_or(24) * 60 * 60
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: u64 = 60 * 60;

    fn utc(text: &str) -> DateTimeUtc {
        format!("{text}Z").parse().expect("test timestamp")
    }

    fn fixed(interval_hours: u64, time: &str) -> SyncSchedule {
        let time = NaiveTime::parse_from_str(time, "%H:%M").expect("test time");
        SyncSchedule::new(interval_hours, Some(time))
    }

    /// Start times of `count` completed ticks of the given lengths (cycled), from a fresh boot
    /// at `boot` — the loop in `tasks::spawn_card_sync` without the work.
    fn run(
        schedule: SyncSchedule,
        boot: DateTimeUtc,
        minutes: &[i64],
        count: usize,
    ) -> Vec<DateTimeUtc> {
        let mut planned = schedule.first_tick(None, boot);
        let mut now = boot;
        minutes
            .iter()
            .cycle()
            .take(count)
            .map(|length| {
                now += planned.delay;
                let started = planned.started_at(now);
                now += TimeDelta::minutes(*length);
                planned = schedule.after_completed(started, now);
                started
            })
            .collect()
    }

    #[test]
    fn start_anchored_ticks_do_not_drift_by_their_duration() {
        let boot = utc("2026-12-27T18:20:00");
        let starts = run(SyncSchedule::new(24, None), boot, &[75], 30);
        for (day, start) in (0..).zip(&starts) {
            assert_eq!(*start, boot + TimeDelta::days(day));
        }
    }

    #[test]
    fn a_daily_slot_holds_whatever_the_ticks_take() {
        let starts = run(
            fixed(24, "16:00"),
            utc("2026-12-27T18:20:00"),
            &[75, 10, 200],
            30,
        );
        // Never synced: once at boot, then only ever at the slot.
        assert_eq!(starts[0], utc("2026-12-27T18:20:00"));
        for (day, start) in (0..).zip(&starts[1..]) {
            assert_eq!(*start, utc("2026-12-28T16:00:00") + TimeDelta::days(day));
        }
    }

    #[test]
    fn a_shorter_interval_adds_slots_through_the_day() {
        let starts = run(fixed(6, "16:30"), utc("2026-12-27T18:20:00"), &[75], 6);
        assert_eq!(
            starts[1..],
            [
                utc("2026-12-27T22:30:00"),
                utc("2026-12-28T04:30:00"),
                utc("2026-12-28T10:30:00"),
                utc("2026-12-28T16:30:00"),
                utc("2026-12-28T22:30:00"),
            ]
        );
    }

    #[test]
    fn a_missed_slot_is_caught_up_at_boot() {
        let schedule = fixed(24, "16:00");
        let now = utc("2026-12-28T20:00:00");
        // Down over the 16:00 slot: the last tick belongs to the day before.
        let planned = schedule.first_tick(Some(utc("2026-12-27T16:00:00")), now);
        assert_eq!(planned.delay, Duration::ZERO);
        assert_eq!(planned.started_at(now), now);
        // And the schedule goes straight back to the slot.
        let next = schedule.after_completed(now, utc("2026-12-28T21:15:00"));
        assert_eq!(next.at, utc("2026-12-29T16:00:00"));
        // Never synced at all is owed a tick too.
        assert_eq!(schedule.first_tick(None, now).delay, Duration::ZERO);
    }

    #[test]
    fn a_restart_after_the_slots_tick_waits_for_the_next_slot() {
        let now = utc("2026-12-28T17:20:00");
        let last = Some(utc("2026-12-28T16:00:00"));
        assert_eq!(
            fixed(24, "16:00").first_tick(last, now).at,
            utc("2026-12-29T16:00:00")
        );
        assert_eq!(
            fixed(6, "16:00").first_tick(last, now).at,
            utc("2026-12-28T22:00:00")
        );
        // Start-anchored: the interval's remainder since the start, not since the finish.
        assert_eq!(
            SyncSchedule::new(24, None).first_tick(last, now).at,
            utc("2026-12-29T16:00:00")
        );
    }

    #[test]
    fn a_late_retry_returns_to_the_slot() {
        let schedule = fixed(24, "16:00");
        // Failed from 16:00 on; the attempt that worked began at 23:30 and crossed midnight.
        let retry = PlannedTick::after(Duration::from_secs(HOUR), utc("2026-12-28T22:30:00"));
        let started = retry.started_at(utc("2026-12-28T23:30:00"));
        let next = schedule.after_completed(started, utc("2026-12-29T00:45:00"));
        assert_eq!(next.at, utc("2026-12-29T16:00:00"));
        // A restart reads the same answer back.
        let boot = utc("2026-12-29T09:00:00");
        assert_eq!(schedule.first_tick(Some(started), boot).at, next.at);
    }

    #[test]
    fn waking_just_before_the_slot_does_not_run_it_twice() {
        let schedule = fixed(24, "16:00");
        let slot = utc("2026-12-28T16:00:00");
        let planned =
            schedule.first_tick(Some(utc("2026-12-27T16:00:00")), utc("2026-12-28T10:00:00"));
        assert_eq!(planned.at, slot);

        let woke = utc("2026-12-28T15:59:57");
        let started = planned.started_at(woke);
        assert_eq!(started, slot);
        // Even a tick so quick that it is over before the slot arrives, restart included.
        let done = woke + TimeDelta::seconds(1);
        assert_eq!(
            schedule.after_completed(started, done).at,
            utc("2026-12-29T16:00:00")
        );
        assert_eq!(
            schedule.first_tick(Some(started), done).at,
            utc("2026-12-29T16:00:00")
        );
    }

    #[test]
    fn a_clock_set_back_does_not_record_a_start_hours_ahead() {
        let planned = PlannedTick::after(Duration::from_secs(HOUR), utc("2026-12-28T15:00:00"));
        let now = utc("2026-12-28T12:00:00");
        assert_eq!(planned.started_at(now), now);
    }

    #[test]
    fn an_overlong_tick_leaves_a_gap() {
        // 75-minute ticks on an hourly interval.
        let started = utc("2026-12-28T16:00:00");
        let done = utc("2026-12-28T17:15:00");
        let next = SyncSchedule::new(1, None).after_completed(started, done);
        assert_eq!(next.delay, MIN_GAP_AFTER_OVERLONG_TICK);
        // Fixed slots skip the one that passed, and one too close to make.
        let schedule = fixed(1, "16:00");
        assert_eq!(
            schedule.after_completed(started, done).at,
            utc("2026-12-28T18:00:00")
        );
        assert_eq!(
            schedule
                .after_completed(started, utc("2026-12-28T17:55:00"))
                .at,
            utc("2026-12-28T19:00:00")
        );
        // A tick that fits its interval keeps the very next slot, however close.
        assert_eq!(
            schedule
                .after_completed(started, utc("2026-12-28T16:55:00"))
                .at,
            utc("2026-12-28T17:00:00")
        );
    }

    #[test]
    fn a_start_in_the_future_waits_instead_of_running() {
        let now = utc("2026-12-28T17:00:00");
        let skewed = Some(utc("2027-03-01T00:00:00"));
        assert_eq!(
            SyncSchedule::new(24, None).first_tick(skewed, now).delay,
            Duration::from_secs(24 * HOUR)
        );
        assert_eq!(
            fixed(24, "16:00").first_tick(skewed, now).at,
            utc("2026-12-29T16:00:00")
        );
    }

    #[test]
    fn slots_count_back_over_midnight() {
        // 00:30 today has not come yet at 00:10, so the newest slot is yesterday's.
        let schedule = fixed(24, "00:30");
        let now = utc("2026-12-28T00:10:00");
        let done = Some(utc("2026-12-27T00:30:00"));
        assert_eq!(
            schedule.first_tick(done, now).at,
            utc("2026-12-28T00:30:00")
        );
        let missed = Some(utc("2026-12-27T00:29:59"));
        assert_eq!(schedule.first_tick(missed, now).delay, Duration::ZERO);
    }

    #[test]
    fn a_zero_interval_is_startup_only_and_ignores_the_time() {
        let schedule = fixed(0, "16:00");
        assert!(schedule.startup_only());
        let now = utc("2026-12-28T17:00:00");
        assert_eq!(schedule.first_tick(Some(now), now).delay, Duration::ZERO);
    }

    #[test]
    fn an_absurd_interval_does_not_overflow() {
        let now = utc("2026-12-28T17:00:00");
        let planned = SyncSchedule::new(u64::MAX, None).after_completed(now, now);
        assert!(planned.delay > Duration::from_secs(24 * HOUR));
    }
}
