//! The assistant's **bounded wait** ([`PlayRegistry::wait_for_change`]): MCP has no push, so a
//! seat with no socket parks one request on the room's change notifier until something it
//! waits for happens ([`WaitUntil`]) — and, optionally, until the table has then gone quiet
//! (the *settle*). One wait per seat ([`Room::begin_wait`]), no table lock across an await and
//! no database connection held, bounded by the caller (`mcp/tools/play` caps it at 45 s).

use std::sync::Arc;
use std::time::Duration;

use crate::play::types::{LogKind, RoomState, RoomStatus, SeatId};

use super::{Adopted, PlayRegistry, Room, WaitSlot};

/// When an assistant's bounded wait ([`PlayRegistry::wait_for_change`]) is over — besides
/// what ends every wait (time up, a newer wait by the same seat, the room closed or leaving
/// memory) and, in a lobby, any lobby change or the start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WaitUntil {
    /// The table's version differs from `since` (a change the caller hasn't seen).
    Change { since: Option<u32> },
    /// The waiting seat has something to do: it is the active seat; the game is no longer
    /// `playing`; the seat is out of the game; or another seat said something in chat after
    /// `after_log_id` (when absent, after the newest log line at the moment the wait began).
    /// Answers at once when that already holds — and when the wait finds a table but the
    /// caller named neither `after_log_id` nor `since` (the version it last saw): it has not
    /// seen this table (the host may have started the game between its lobby read and this
    /// wait), so it must read it before it waits for anything — never settled
    /// ([`PlayRegistry::wait_for_change`]'s `settle`), nor is any wait that began in a lobby.
    YourTurn {
        after_log_id: Option<u32>,
        since: Option<u32>,
    },
}

/// A [`WaitUntil`] resolved against the room as the wait began (the first look, under the
/// table lock): the chat baseline is fixed then, and whether the room was still a lobby.
enum Condition {
    Change {
        since: Option<u32>,
    },
    YourTurn {
        /// Chat lines with a greater id end the wait.
        chat_after: u32,
        /// The caller hasn't seen a table yet: the wait began in the lobby (the start — the
        /// opening hand — ends it), or it found a table the caller named no version or log
        /// line of (it answers at once).
        unseen_table: bool,
    },
}

impl Condition {
    /// Whether this condition, once met on a table, may settle: not a `your_turn` wait on a
    /// table the caller has not seen (it reads now — the opening hand must not be slept
    /// through). A `change` wait past a stale `since` does settle: that is the burst it is for.
    fn settles(&self) -> bool {
        !matches!(
            self,
            Condition::YourTurn {
                unseen_table: true,
                ..
            }
        )
    }

    fn resolve(until: WaitUntil, state: Option<&RoomState>) -> Self {
        match until {
            WaitUntil::Change { since } => Condition::Change { since },
            WaitUntil::YourTurn {
                after_log_id,
                since,
            } => Condition::YourTurn {
                chat_after: after_log_id.unwrap_or_else(|| {
                    state
                        .and_then(|state| state.log.last())
                        .map_or(0, |entry| entry.id)
                }),
                unseen_table: state.is_none() || (after_log_id.is_none() && since.is_none()),
            },
        }
    }

    /// Whether the wait is over, judged on the table under its lock. It decides only *when*
    /// the caller re-reads (through the view); what it reads here is public at the table:
    /// the version, the status, whose turn it is, whether `seat` is out, and the chat lines.
    fn met(&self, state: Option<&RoomState>, seat: SeatId) -> bool {
        let Some(state) = state else {
            // A lobby has no table: only a lobby change (the notifier) ends the wait.
            return false;
        };
        match *self {
            Condition::Change { since } => since != Some(state.version),
            Condition::YourTurn {
                chat_after,
                unseen_table,
            } => {
                unseen_table
                    || state.status != RoomStatus::Playing
                    || state.turn.active_seat == Some(seat)
                    || state.seats.iter().any(|s| s.id == seat && s.out)
                    || state
                        .log
                        .iter()
                        .rev()
                        .take_while(|e| e.id > chat_after)
                        .any(|e| e.kind == LogKind::Chat && e.seat != Some(seat))
            }
        }
    }
}

impl PlayRegistry {
    /// Wait — **without** holding the table lock or anything else — until `until` holds
    /// ([`WaitUntil`]: the table moved past a version, or it is `seat`'s turn to act), or
    /// `timeout` passes. Answers immediately when the condition already holds; while the room
    /// is a lobby (no table, no version) any lobby push, the start, or a seat leaving ends the
    /// wait in either mode. The caller re-reads afterwards; this only decides *when*: the
    /// condition is judged under the table lock on what is public at the table (version,
    /// status, turn, the seat's `out`, chat lines), and the answer goes through the view.
    ///
    /// It also ends at once when the room stops being the live entry — closed
    /// ([`close_room`](Self::close_room) notifies) or evicted (the sweep notifies the rooms it
    /// drops) — so the caller's re-read answers what is true now (a closed room's not-found,
    /// or the re-hydrated table) instead of sleeping on a room nobody writes to; and when a
    /// newer wait by the same `seat` supersedes it ([`Room::begin_wait`]: one wait per seat).
    /// A wait in flight keeps the room from counting as idle.
    ///
    /// **The settle.** With a non-zero `settle`, a condition that holds on a table still
    /// `playing` (with `seat` still in the game) does not end the wait yet: it goes on until
    /// the table's version has not changed for `settle` — each further change restarts that
    /// quiet timer — so a burst of small changes (the user tapping their life down one point at
    /// a time, declaring blockers card by card) is one answer instead of one wake-up each. It
    /// is the **same** wait (the same slot, the same receiver — subscribed before the first
    /// look, so no change between the condition and the settle is missed) and it never runs
    /// past `timeout`; everything that ends a wait at once still does (the game over, the seat
    /// out, the room closed or gone from memory, a newer wait). It never settles a wait that
    /// **began in the lobby** (either mode: the start answers at once) nor a `your_turn` wait
    /// on a table the caller named neither a version nor a log line of — both are a table the
    /// caller has not seen. A `change` wait past a stale `since` and a `your_turn` wait ended
    /// by the turn passing do settle.
    ///
    /// Bounded by the caller (`mcp/tools/play` caps it), and free of the database: the waiter
    /// resolved its seat before and re-reads after, so a long wait never pins a connection.
    pub(crate) async fn wait_for_change(
        &self,
        room: &Arc<Room>,
        seat: SeatId,
        until: WaitUntil,
        timeout: Duration,
        settle: Duration,
    ) {
        let room = match self.adopt(room) {
            Adopted::Live => room.clone(),
            Adopted::Moved(live) => live,
            Adopted::Gone => return,
        };
        let slot = room.begin_wait(seat);
        // Subscribe before looking, so a change between the look and the wait still wakes us.
        let mut rx = room.changed.subscribe();
        let deadline = tokio::time::Instant::now() + timeout;
        let mut condition: Option<Condition> = None;
        // Whether the first look found no table: the start then ends the wait at once, in
        // either mode — the opening hand is never slept through.
        let mut began_in_lobby = false;
        let settle_from = loop {
            if !self.is_live(&room) {
                return;
            }
            {
                let table = room.table.lock().await;
                let state = table.state.as_ref();
                let condition = condition.get_or_insert_with(|| {
                    began_in_lobby = state.is_none();
                    Condition::resolve(until, state)
                });
                if condition.met(state, seat) {
                    if began_in_lobby || !condition.settles() {
                        return;
                    }
                    break state.and_then(|state| settling_version(state, seat));
                }
            }
            tokio::select! {
                changed = tokio::time::timeout_at(deadline, rx.changed()) => match changed {
                    // Something moved: a lobby is done waiting (its re-read is the answer); a
                    // table loops to re-check liveness and the condition, since a change may
                    // have been one the caller had seen or doesn't wait for.
                    Ok(Ok(())) => {
                        if room.table.lock().await.state.is_none() {
                            return;
                        }
                    }
                    // The time is up. (`Err` from `changed()` would mean the sender dropped,
                    // which cannot happen while this handle holds the room — but a closed
                    // channel is no reason to spin.)
                    Ok(Err(_)) | Err(_) => return,
                },
                () = slot.cancel.notified() => return,
            }
        };
        if let Some(version) = settle_from
            && !settle.is_zero()
        {
            self.settle(&room, &slot, &mut rx, seat, version, settle, deadline)
                .await;
        }
    }

    /// The settle phase of [`wait_for_change`](Self::wait_for_change): wait until `version`
    /// has stood for `settle`, restarting the quiet timer on every new version, never past
    /// `deadline`; end at once when the room leaves memory or closes, the game stops being
    /// `playing`, `seat` is out, or a newer wait supersedes this one. A wake-up that changed no
    /// version (a seat's sockets closing) keeps the timer it had.
    #[allow(clippy::too_many_arguments)]
    async fn settle(
        &self,
        room: &Arc<Room>,
        slot: &WaitSlot<'_>,
        rx: &mut tokio::sync::watch::Receiver<u64>,
        seat: SeatId,
        mut version: u32,
        settle: Duration,
        deadline: tokio::time::Instant,
    ) {
        let mut quiet_until = (tokio::time::Instant::now() + settle).min(deadline);
        loop {
            tokio::select! {
                changed = tokio::time::timeout_at(quiet_until, rx.changed()) => match changed {
                    Ok(Ok(())) => {
                        if !self.is_live(room) {
                            return;
                        }
                        let table = room.table.lock().await;
                        let Some(now) = table
                            .state
                            .as_ref()
                            .and_then(|state| settling_version(state, seat))
                        else {
                            return;
                        };
                        if now != version {
                            version = now;
                            quiet_until = (tokio::time::Instant::now() + settle).min(deadline);
                        }
                    }
                    // Quiet for the whole settle, or the wait's own deadline: either way, done.
                    Ok(Err(_)) | Err(_) => return,
                },
                () = slot.cancel.notified() => return,
            }
        }
    }
}

/// The version a settle starts from, or `None` when the table is past settling: the game is
/// no longer `playing`, or `seat` is out of it — the caller has something to read now.
fn settling_version(state: &RoomState, seat: SeatId) -> Option<u32> {
    (state.status == RoomStatus::Playing && !state.seats.iter().any(|s| s.id == seat && s.out))
        .then_some(state.version)
}
