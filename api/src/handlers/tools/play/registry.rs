//! The live tables: every room that currently has (or recently had) a socket on it, held in
//! memory, plus the background sweeper that writes them back.
//!
//! **Why in memory at all.** A table action is a socket frame, not a request: tapping a
//! creature or drawing a card must fan out to four other players in microseconds, and every
//! one of them would otherwise cost a `SELECT` + `UPDATE` of a multi-hundred-kilobyte JSON
//! blob. So the authoritative [`RoomState`] lives here behind one mutex per room, the socket
//! loop mutates it directly, and durability is a **debounce**: a dirty room is written back
//! by [`spawn_sweeper`] every [`SWEEP_INTERVAL`]. The cost of that trade is bounded and
//! stated — a crash loses at most a couple of seconds of a manual game, which is the same
//! thing a dropped connection already costs — and the upside is that the hot path touches no
//! database at all.
//!
//! **Hydration is lazy and one-way.** A room enters the map the first time anything touches
//! it (a socket connecting, a REST read asking who's connected), reading `play_rooms.state`
//! if it is set. It leaves again once it has been **idle** for [`EVICT_AFTER`] — no socket,
//! no assistant waiting on it, and no assistant read or move (an assistant seat has no socket,
//! so its activity resets the same idle clock) — **and has been written back successfully**:
//! a failed write-back keeps the room dirty and in memory rather than trading a live table for
//! a stale row, and the eviction re-checks, under the map lock and the room's own table lock
//! taken without waiting, that nothing landed or is landing since that write.
//!
//! **No write reaches an orphan.** Whoever was handed an `Arc<Room>` may find, by the time it
//! takes the table lock, that a sweep evicted it. A socket re-validates as it registers
//! ([`PlayRegistry::register`]); an assistant's read, move and wait re-validate under the table
//! lock ([`PlayRegistry::apply_for_caller`], [`PlayRegistry::read_for`]) and move to the live
//! entry if there is a newer one — so a move the assistant is told about is a move on the
//! table the sweeper persists. Connection counts are deliberately not
//! meaningful in the column: hydration zeroes them and `start` seeds them from the live
//! sockets, because presence is a property of this process and nothing else.
//!
//! **One lock order, always.** `table` (the async mutex holding the state) is taken before
//! `connections` (a sync mutex held only long enough to clone the senders), and never the
//! other way round. Outbound frames go to an unbounded channel drained by a per-connection
//! writer task in [`super::ws`], so a slow client can never stall the room's mutex.
//!
//! The lobby is the one state that is *not* here: a room in `lobby` has no `RoomState` (it is
//! its seat rows), so the registry only carries its connections and pushes
//! [`RoomSummary`] frames at them when a REST write changes something.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::Utc;
use sea_orm::{ActiveModelTrait, DatabaseConnection, EntityTrait, Set};

use crate::entities::prelude::PlayRoom;
use crate::entities::{play_room, play_seat};
use crate::error::AppError;
use crate::play::engine::{self, ActionError};
use crate::play::rng::PlayRng;
use crate::play::types::{
    Action, LogKind, Patch, Peek, RoomState, RoomStatus, RoomSummary, SeatId, ServerMessage,
    Snapshot,
};
use crate::play::view;

/// How often dirty rooms are written back (and idle ones evicted).
pub(crate) const SWEEP_INTERVAL: Duration = Duration::from_secs(2);
/// How long a room with no connections stays in memory before it is persisted and dropped.
pub(crate) const EVICT_AFTER: Duration = Duration::from_secs(10 * 60);

/// The close code every server-initiated, final close uses (the room is gone, or the seat
/// was removed). The SPA treats any `4xxx` as "don't reconnect" — see `lib/playSocket.ts`.
pub(crate) const CLOSE_ROOM_GONE: u16 = 4004;

/// What the writer task of one connection is asked to do. Almost always just "send this
/// frame"; [`Outbound::Close`] is the server saying goodbye, and carries the close code the
/// socket should end on so the SPA can tell *why* (`4004` room gone, `4008` flooding — see
/// [`super::ws`]) rather than seeing an anonymous drop.
pub(crate) enum Outbound {
    Frame(ServerMessage),
    /// A protocol-level WebSocket ping (the keepalive the server sends of its own accord).
    /// It rides the same queue as the frames so a dead peer is noticed by the writer task
    /// failing, never by the read loop guessing.
    Ping,
    Close(ServerMessage, u16),
}

/// One open socket on a room.
struct Connection {
    id: u64,
    /// The seat this connection holds, or `None` for a spectator.
    seat: Option<SeatId>,
    tx: tokio::sync::mpsc::UnboundedSender<Outbound>,
}

/// A room's connection set, plus when it last became idle (for eviction).
struct Connections {
    entries: Vec<Connection>,
    /// When the room last had no socket **and** last saw an assistant read, move or wait —
    /// `None` while a socket is open. The idle clock eviction reads.
    empty_since: Option<Instant>,
    /// The assistant seats with a bounded wait in flight: the ticket of each seat's newest
    /// wait and the signal that ends it. At most one per seat — a newer wait supersedes the
    /// older one ([`Room::begin_wait`]) — and a room with any is never idle.
    waits: HashMap<SeatId, (u64, Arc<tokio::sync::Notify>)>,
    next_wait: u64,
}

impl Connections {
    fn new() -> Self {
        Connections {
            entries: Vec::new(),
            empty_since: Some(Instant::now()),
            waits: HashMap::new(),
            next_wait: 0,
        }
    }

    /// Nothing has used the room for [`EVICT_AFTER`]: no socket, no assistant waiting, and no
    /// assistant read or move since the idle clock last started.
    fn idle(&self) -> bool {
        self.entries.is_empty()
            && self.waits.is_empty()
            && self
                .empty_since
                .is_some_and(|since| since.elapsed() >= EVICT_AFTER)
    }

    /// An assistant used the room: restart the idle clock (a room with a socket has none).
    fn touch(&mut self) {
        if self.entries.is_empty() {
            self.empty_since = Some(Instant::now());
        }
    }
}

/// Whether an assistant's handle on a room is still the live entry ([`PlayRegistry::adopt`]).
enum Adopted {
    /// It is (or it was evicted and has been put back — nothing newer existed).
    Live,
    /// Someone re-hydrated the room meanwhile: use that one.
    Moved(Arc<Room>),
    /// The room was closed.
    Gone,
}

/// The room an assistant asked about was closed while it asked — the tool answers the same
/// not-found an unknown code gets.
#[derive(Debug)]
pub(crate) struct RoomGone;

/// Why an assistant's move was not applied.
#[derive(Debug)]
pub(crate) enum CallerError {
    /// The room was closed under it.
    Gone,
    /// The engine refused the move (nothing changed).
    Action(ActionError),
}

impl From<ActionError> for CallerError {
    fn from(err: ActionError) -> Self {
        CallerError::Action(err)
    }
}

/// What an assistant's accepted move answers its own request with — all of it as the acting
/// seat may see it: the table after the move ([`view::snapshot_for`] with the actor as viewer,
/// after any presence mark, so its version is the final one), the private peek, and the move's
/// own per-viewer [`Patch`] ([`view::patch_for`] for the actor — the very filter its socket
/// would have had applied), so the tool can say what this one move changed without reading
/// the state itself.
#[derive(Debug)]
pub(crate) struct CallerMove {
    pub snapshot: Snapshot,
    pub peek: Option<Peek>,
    pub patch: Patch,
}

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
    /// wait), so it must read it before it waits for anything.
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

/// One assistant seat's wait in flight: registered on the room while it lives, so the room is
/// not idle, and dropped (deregistering, restarting the idle clock) however the wait ends —
/// the request finishing or its future being dropped with a closed connection.
struct WaitSlot<'a> {
    room: &'a Room,
    seat: SeatId,
    ticket: u64,
    cancel: Arc<tokio::sync::Notify>,
}

impl Drop for WaitSlot<'_> {
    fn drop(&mut self) {
        let mut connections = self
            .room
            .connections
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if connections
            .waits
            .get(&self.seat)
            .is_some_and(|(ticket, _)| *ticket == self.ticket)
        {
            connections.waits.remove(&self.seat);
        }
        connections.touch();
    }
}

/// The mutable half of a live room: the table itself (absent while it is a lobby), the RNG
/// that shuffles it, and whether it has changed since the last sweep.
struct Table {
    state: Option<RoomState>,
    /// Built on first use, never persisted — a shuffle only has to be fair, not reproducible
    /// (see [`crate::play::rng`]). Lazy so a lobby-only room never pays for it.
    rng: Option<PlayRng>,
    dirty: bool,
}

/// One live room.
pub(crate) struct Room {
    pub id: i32,
    table: tokio::sync::Mutex<Table>,
    connections: Mutex<Connections>,
    /// A change counter for the one reader that has no socket to be pushed to: an assistant
    /// seat waiting over MCP ([`PlayRegistry::wait_for_change`]). Bumped by every write that
    /// already fans out to the sockets (an applied action, a presence change, the start, a
    /// lobby push, a seat or room closing), after that fan-out — so a waiter wakes for exactly
    /// what a socket would have been told. The value means nothing but "it moved".
    changed: tokio::sync::watch::Sender<u64>,
    /// Set by [`PlayRegistry::close_room`] before it drops the room from the map, so an
    /// assistant holding this handle never puts a closed room back ([`PlayRegistry::adopt`]).
    closed: std::sync::atomic::AtomicBool,
}

impl Room {
    fn new(id: i32, state: Option<RoomState>) -> Self {
        Room {
            id,
            table: tokio::sync::Mutex::new(Table {
                state,
                rng: None,
                dirty: false,
            }),
            connections: Mutex::new(Connections::new()),
            changed: tokio::sync::watch::Sender::new(0),
            closed: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// An assistant read or moved: restart the idle clock.
    fn touch(&self) {
        self.connections
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .touch();
    }

    /// Register `seat`'s wait, superseding (and ending) any older wait the same seat still
    /// has in flight — so one assistant seat holds at most one parked request.
    fn begin_wait(&self, seat: SeatId) -> WaitSlot<'_> {
        let cancel = Arc::new(tokio::sync::Notify::new());
        let mut connections = self.connections.lock().unwrap_or_else(|e| e.into_inner());
        connections.next_wait = connections.next_wait.wrapping_add(1);
        let ticket = connections.next_wait;
        if let Some((_, older)) = connections.waits.insert(seat, (ticket, cancel.clone())) {
            // A stored permit: the older wait ends even if it is not being polled right now.
            older.notify_one();
        }
        connections.touch();
        WaitSlot {
            room: self,
            seat,
            ticket,
            cancel,
        }
    }

    /// Wake every assistant waiting on this room.
    fn notify(&self) {
        self.changed.send_modify(|n| *n = n.wrapping_add(1));
    }

    /// A snapshot of the table for `viewer`, or `None` while the room is a lobby.
    ///
    /// Test-only: the socket's own opening frame goes through
    /// [`PlayRegistry::send_snapshot`], which builds *and* enqueues it under the state lock so
    /// nothing can overtake it. Reading one out on its own is only ever a test asking what the
    /// table holds.
    #[cfg(test)]
    pub(crate) async fn snapshot_for(&self, viewer: Option<SeatId>) -> Option<Snapshot> {
        let table = self.table.lock().await;
        table
            .state
            .as_ref()
            .map(|state| view::snapshot_for(state, viewer))
    }

    /// Test-only: the whole table in the clear — what a test compares a view **against** to
    /// prove the view hid it. Never a source for anything sent.
    #[cfg(test)]
    pub(crate) async fn state_in_the_clear(&self) -> Option<RoomState> {
        self.table.lock().await.state.clone()
    }

    /// The seats with at least one live socket.
    fn connected_seats(&self) -> HashSet<SeatId> {
        let entries = self.connections.lock().unwrap_or_else(|e| e.into_inner());
        entries.entries.iter().filter_map(|c| c.seat).collect()
    }

    /// How many sockets that seat holds right now.
    fn seat_connection_count(&self, seat: SeatId) -> usize {
        let entries = self.connections.lock().unwrap_or_else(|e| e.into_inner());
        entries
            .entries
            .iter()
            .filter(|c| c.seat == Some(seat))
            .count()
    }
}

/// Every live room, keyed by `play_rooms.id`.
pub struct PlayRegistry {
    rooms: Mutex<HashMap<i32, Arc<Room>>>,
    next_connection_id: AtomicU64,
}

impl Default for PlayRegistry {
    fn default() -> Self {
        PlayRegistry {
            rooms: Mutex::new(HashMap::new()),
            next_connection_id: AtomicU64::new(1),
        }
    }
}

impl PlayRegistry {
    /// The live room for `row`, hydrating it from `play_rooms.state` on first touch.
    ///
    /// Hydration is best-effort: a `state` column that no longer parses (a schema change
    /// under a persisted table) yields a room with no table rather than a failed request —
    /// the host can start a new game, which is the only honest recovery.
    pub(crate) fn room_for(&self, row: &play_room::Model) -> Arc<Room> {
        let mut rooms = self.rooms.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(room) = rooms.get(&row.id) {
            return room.clone();
        }
        let state = row.state.as_deref().and_then(|json| {
            serde_json::from_str::<RoomState>(json)
                .inspect_err(|err| {
                    tracing::warn!(room = row.id, error = %err, "discarding unreadable play room state");
                })
                .ok()
        });
        // Presence is a property of *this* process: the live sockets are the only source, and
        // a hydrated room has none. The column may well carry the counts the table had when it
        // was last swept, so they are zeroed here rather than trusted — otherwise a restart
        // would show a pod of players who are all, in fact, gone.
        let state = state.map(|mut state: RoomState| {
            for seat in &mut state.seats {
                seat.connections = 0;
            }
            state
        });
        let room = Arc::new(Room::new(row.id, state));
        rooms.insert(row.id, room.clone());
        room
    }

    /// The live room already in memory for `room_id`, if any (never hydrates).
    fn live(&self, room_id: i32) -> Option<Arc<Room>> {
        self.rooms
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&room_id)
            .cloned()
    }

    /// Whether the live table says the deck seal no longer has anything to protect for
    /// `assistant_seat` — the game is over, or that assistant seat is out of it (conceded or
    /// eliminated) — read under the table lock. The table's own state runs up to one sweep ahead
    /// of `play_rooms.status` (a finish is persisted by the sweeper, not synchronously like the
    /// start), so the seal (`seal::sealed_decks_for`) lifts at once rather than a sweep later.
    /// `false` for a room that is not in memory: the seal then keeps to the row (still
    /// `playing` = still sealed); any read of the table (`get_play_table`) hydrates it, after
    /// which this answers. Never hydrates itself.
    pub(crate) async fn seal_lifted_in_memory(&self, room_id: i32, assistant_seat: SeatId) -> bool {
        let Some(room) = self.live(room_id) else {
            return false;
        };
        let table = room.table.lock().await;
        table.state.as_ref().is_some_and(|state| {
            state.status == RoomStatus::Finished
                || state
                    .seats
                    .iter()
                    .any(|seat| seat.id == assistant_seat && seat.out)
        })
    }

    /// Whether `room` is still the entry the map holds (it was not evicted or closed).
    fn is_live(&self, room: &Arc<Room>) -> bool {
        self.rooms
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&room.id)
            .is_some_and(|existing| Arc::ptr_eq(existing, room))
    }

    /// Re-validate an assistant's handle under the map lock, as [`register`](Self::register)
    /// does for a socket: still live, or evicted with nothing newer (put back — it was
    /// persisted before it was evicted, so it is still the freshest copy), or superseded by a
    /// re-hydrated room, or closed (never put back). Called with the room's table lock held by
    /// the callers that write, which is what makes "live" still true when they write: the
    /// eviction takes that lock without waiting and leaves a locked room alone.
    fn adopt(&self, room: &Arc<Room>) -> Adopted {
        let mut rooms = self.rooms.lock().unwrap_or_else(|e| e.into_inner());
        match rooms.get(&room.id) {
            Some(existing) if Arc::ptr_eq(existing, room) => Adopted::Live,
            Some(existing) => Adopted::Moved(existing.clone()),
            None if room.closed.load(Ordering::Acquire) => Adopted::Gone,
            None => {
                rooms.insert(room.id, room.clone());
                Adopted::Live
            }
        }
    }

    /// Which seats of `room_id` have a live socket. Empty for a room nobody has opened, which
    /// is exactly right: presence is a property of the process, not of the row.
    pub(crate) fn connected_seats(&self, room_id: i32) -> HashSet<SeatId> {
        self.live(room_id)
            .map(|room| room.connected_seats())
            .unwrap_or_default()
    }

    /// Register a new socket and return the room it actually landed on, its id, and the
    /// receiving half of its outbound queue.
    ///
    /// The room comes back because the `Arc` the caller was handed may have stopped being the
    /// live entry in between: [`room_for`](Self::room_for) and this call are two lock
    /// acquisitions, and a sweep can evict an idle room between them. Re-validating under the
    /// map lock is what stops a reconnecting socket from being attached to an orphan — a room
    /// nothing else can reach, whose patches nobody else would ever see.
    pub(crate) fn register(
        &self,
        room: &Arc<Room>,
        seat: Option<SeatId>,
    ) -> (
        Arc<Room>,
        u64,
        tokio::sync::mpsc::UnboundedReceiver<Outbound>,
    ) {
        let id = self.next_connection_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let mut rooms = self.rooms.lock().unwrap_or_else(|e| e.into_inner());
        let live = match rooms.get(&room.id) {
            // Still the live entry: the ordinary case.
            Some(existing) if Arc::ptr_eq(existing, room) => room.clone(),
            // Someone else re-hydrated the room while we were away — join *that* table.
            Some(existing) => existing.clone(),
            // The sweeper evicted it; this handle is still the freshest thing anyone has, so
            // put it back rather than hydrating a second copy of the same table.
            None => {
                rooms.insert(room.id, room.clone());
                room.clone()
            }
        };
        {
            let mut entries = live.connections.lock().unwrap_or_else(|e| e.into_inner());
            entries.entries.push(Connection { id, seat, tx });
            entries.empty_since = None;
        }
        (live, id, rx)
    }

    /// Drop a socket. The room stays in memory until the sweeper ages it out.
    pub(crate) fn unregister(&self, room: &Arc<Room>, conn_id: u64) {
        let mut entries = room.connections.lock().unwrap_or_else(|e| e.into_inner());
        entries.entries.retain(|c| c.id != conn_id);
        if entries.entries.is_empty() {
            entries.empty_since = Some(Instant::now());
        }
    }

    /// Push a fresh lobby frame at everyone watching `room_id` — called by every REST write
    /// that changes who is at the table, so a lobby page never has to poll.
    pub(crate) fn push_lobby(&self, room_id: i32, summary: RoomSummary) {
        let Some(room) = self.live(room_id) else {
            return;
        };
        {
            let entries = room.connections.lock().unwrap_or_else(|e| e.into_inner());
            for conn in &entries.entries {
                let _ = conn.tx.send(Outbound::Frame(ServerMessage::Lobby {
                    room: RoomSummary {
                        viewer_seat: conn.seat,
                        ..summary.clone()
                    },
                    viewer_seat: conn.seat,
                }));
            }
        }
        room.notify();
    }

    /// Send one frame to one connection (silently dropped if its writer task has already
    /// gone — a socket that closed mid-fan-out is an ordinary outcome, not an error).
    pub(crate) fn send_one(&self, room: &Arc<Room>, conn_id: u64, message: ServerMessage) {
        let entries = room.connections.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(conn) = entries.entries.iter().find(|c| c.id == conn_id) {
            let _ = conn.tx.send(Outbound::Frame(message));
        }
    }

    /// Send a protocol-level ping to one connection (the server's own keepalive).
    pub(crate) fn ping_one(&self, room: &Arc<Room>, conn_id: u64) {
        let entries = room.connections.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(conn) = entries.entries.iter().find(|c| c.id == conn_id) {
            let _ = conn.tx.send(Outbound::Ping);
        }
    }

    /// Build this connection's [`Snapshot`] **and enqueue it while the state lock is still
    /// held**, answering `false` when the room is still a lobby (which has no table, and whose
    /// opening frame the caller builds from the seat rows instead).
    ///
    /// The two halves are inseparable on purpose: building the snapshot, dropping the lock and
    /// *then* sending it would let an action applied in between put its patch on this
    /// connection's queue ahead of the older snapshot, and the client would fold a newer patch
    /// into a staler view. Under the lock the queue is monotonic by construction.
    pub(crate) async fn send_snapshot(
        &self,
        room: &Arc<Room>,
        conn_id: u64,
        viewer: Option<SeatId>,
    ) -> bool {
        let table = room.table.lock().await;
        let Some(state) = table.state.as_ref() else {
            return false;
        };
        let snapshot = view::snapshot_for(state, viewer);
        let entries = room.connections.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(conn) = entries.entries.iter().find(|c| c.id == conn_id) {
            let _ = conn
                .tx
                .send(Outbound::Frame(ServerMessage::Snapshot { snapshot }));
        }
        true
    }

    /// Send one last frame to one connection and close it with `code`.
    pub(crate) fn close_one(
        &self,
        room: &Arc<Room>,
        conn_id: u64,
        message: ServerMessage,
        code: u16,
    ) {
        let entries = room.connections.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(conn) = entries.entries.iter().find(|c| c.id == conn_id) {
            let _ = conn.tx.send(Outbound::Close(message, code));
        }
    }

    /// Apply one seat's action to the table and fan the resulting patch out to every
    /// connection **as that connection is allowed to see it** — this is the only place a
    /// table delta reaches the wire, so it is the choke point that keeps a library order or
    /// someone else's hand off it.
    ///
    /// The private `peek` answer (a scry, a library search) goes to the one socket that asked,
    /// not to the seat: two tabs of the same player are two viewers, and only the one that
    /// pressed the button is expecting an answer.
    pub(crate) async fn apply_action(
        &self,
        room: &Arc<Room>,
        conn_id: u64,
        actor: SeatId,
        action: Action,
    ) -> Result<(), ActionError> {
        let mut table = room.table.lock().await;
        let Table { state, rng, dirty } = &mut *table;
        let Some(state) = state.as_mut() else {
            return Err(ActionError::NotPlaying);
        };
        let (peek, _) = apply_and_fan_out(room, state, rng, dirty, actor, action)?;
        if let Some(peek) = peek {
            let entries = room.connections.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(conn) = entries.entries.iter().find(|c| c.id == conn_id) {
                let _ = conn.tx.send(Outbound::Frame(ServerMessage::Peek { peek }));
            }
        }
        Ok(())
    }

    /// [`apply_action`](Self::apply_action) for the one actor with no socket: an **assistant
    /// seat** playing over MCP. The same choke point — the engine applies it, the version
    /// bumps by one and every connected socket gets its own per-viewer patch — but the private
    /// `peek` answer goes back to the **calling request** instead of a connection, and so do
    /// the table as `actor` now sees it and the move's own patch for `actor` ([`CallerMove`],
    /// both built under the same lock, through `view.rs`, with `actor` as the viewer — never
    /// anyone else's view).
    ///
    /// The handle is re-validated under the table lock first ([`adopt`](Self::adopt)), so the
    /// move lands on the live table the sweeper persists and never on an evicted orphan, and
    /// the room's idle clock restarts. Only a move the engine **accepted** marks the seat
    /// present ([`mark_present_locked`], after the move: its own version and patch), so a
    /// refused move changes nothing at all.
    pub(crate) async fn apply_for_caller(
        &self,
        room: &Arc<Room>,
        actor: SeatId,
        action: Action,
    ) -> Result<CallerMove, CallerError> {
        let mut room = room.clone();
        loop {
            let mut table = room.table.lock().await;
            match self.adopt(&room) {
                Adopted::Live => {}
                Adopted::Moved(live) => {
                    drop(table);
                    room = live;
                    continue;
                }
                Adopted::Gone => return Err(CallerError::Gone),
            }
            room.touch();
            let Table { state, rng, dirty } = &mut *table;
            let Some(state) = state.as_mut() else {
                return Err(CallerError::Action(ActionError::NotPlaying));
            };
            let (peek, changes) = apply_and_fan_out(&room, state, rng, dirty, actor, action)?;
            // The move's own patch, before any presence mark adds a version of its own.
            let patch = view::patch_for(state, &changes, Some(actor));
            mark_present_locked(&room, state, dirty, actor);
            return Ok(CallerMove {
                snapshot: view::snapshot_for(state, Some(actor)),
                peek,
                patch,
            });
        }
    }

    /// The table as `viewer` sees it — `Ok(None)` while the room is still a lobby, `Err` when
    /// it was closed. Re-validates the handle like [`apply_for_caller`](Self::apply_for_caller)
    /// and restarts the idle clock. For an assistant seat (`mark_present`), the seat is first
    /// shown as present: an assistant has no socket whose arrival could say so, so its first
    /// read or accepted move after the table is built (or comes back into memory) is that
    /// arrival, through `engine::set_connected` like any other. It is never marked gone — MCP
    /// has no disconnect — so it stays lit until the table next leaves memory.
    pub(crate) async fn read_for(
        &self,
        room: &Arc<Room>,
        viewer: SeatId,
        mark_present: bool,
    ) -> Result<Option<Snapshot>, RoomGone> {
        let mut room = room.clone();
        loop {
            let mut table = room.table.lock().await;
            match self.adopt(&room) {
                Adopted::Live => {}
                Adopted::Moved(live) => {
                    drop(table);
                    room = live;
                    continue;
                }
                Adopted::Gone => return Err(RoomGone),
            }
            room.touch();
            let Table { state, dirty, .. } = &mut *table;
            let Some(state) = state.as_mut() else {
                return Ok(None);
            };
            if mark_present {
                mark_present_locked(&room, state, dirty, viewer);
            }
            return Ok(Some(view::snapshot_for(state, Some(viewer))));
        }
    }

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
    /// Bounded by the caller (`mcp/tools/play` caps it), and free of the database: the waiter
    /// resolved its seat before and re-reads after, so a long wait never pins a connection.
    pub(crate) async fn wait_for_change(
        &self,
        room: &Arc<Room>,
        seat: SeatId,
        until: WaitUntil,
        timeout: Duration,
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
        loop {
            if !self.is_live(&room) {
                return;
            }
            {
                let table = room.table.lock().await;
                let state = table.state.as_ref();
                let condition = condition.get_or_insert_with(|| Condition::resolve(until, state));
                if condition.met(state, seat) {
                    return;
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
        }
    }

    /// Lobby -> playing: build the table from the seats' loaded decks, deal, persist, and send
    /// every connection its own [`Snapshot`].
    ///
    /// The build happens here rather than in the engine because it is the one step that needs
    /// the database (the seats and their stored decklists); everything after it is pure.
    pub(crate) async fn start(
        &self,
        db: &DatabaseConnection,
        room: &Arc<Room>,
        row: &play_room::Model,
        seats: &[play_seat::Model],
    ) -> Result<(), ActionError> {
        let mut table = room.table.lock().await;
        // The lobby gate again, this time under the lock that decides it. The caller checked
        // the row, but two `start` frames can pass that check together (a double-click, two
        // host tabs) and the second must not deal a second opening hand over the first.
        if table.state.is_some() {
            return Err(ActionError::NotLobby);
        }
        let seat_states = seats
            .iter()
            .map(|seat| {
                let mut built = engine::new_seat_state(
                    seat.id,
                    seat.seat_index,
                    seat.display_name.clone(),
                    seat.user_id == Some(row.host_user_id),
                    super::seat_deck(seat),
                    seat.deck_name.clone(),
                    row.starting_life,
                );
                built.is_assistant = seat.assistant_user_id.is_some();
                built
            })
            .collect();
        let mut state = engine::new_room_state(&row.format, row.starting_life, seat_states);
        // Presence carries over from the lobby: everyone watching already has a socket, and a
        // table that opened with every seat greyed out would be lying about the room it was
        // just built from. The count is seeded as a flag (0 or 1) because the registry only
        // ever tells the engine about the 0<->1 transitions — a second tab is not a second
        // player — so anything larger could never be decremented back to "gone".
        let live = room.connected_seats();
        for seat in &mut state.seats {
            seat.connections = u32::from(live.contains(&seat.id));
        }
        let rng = table.rng.get_or_insert_with(PlayRng::from_entropy);
        engine::start_game(&mut state, rng, Utc::now())?;

        // A started game is the one transition worth a synchronous write: the status change
        // is what every later REST read and every reconnect resolves against, so it must not
        // wait on the sweeper. It is also the one write whose failure is *not* survivable —
        // a table installed over a row that still says `lobby` would deal hands the next
        // reconnect could never resolve against — so the table is installed only after it.
        if persist(db, row.id, &state, RoomStatus::Playing).await != Persisted::Written {
            return Err(ActionError::Invalid(
                "couldn't save the table; try starting again",
            ));
        }

        // Sent before the state is installed rather than after, so no `expect` is needed to
        // read back what we just built — a request path never panics.
        {
            let entries = room.connections.lock().unwrap_or_else(|e| e.into_inner());
            for conn in &entries.entries {
                let _ = conn.tx.send(Outbound::Frame(ServerMessage::Snapshot {
                    snapshot: view::snapshot_for(&state, conn.seat),
                }));
            }
        }
        table.state = Some(state);
        table.dirty = false;
        drop(table);
        room.notify();
        Ok(())
    }

    /// A socket for `seat` came or went. Only the 0<->1 transitions are interesting (a second
    /// tab is not a second player), so the count is consulted before the engine is told.
    ///
    /// Answers **`false` when the room is still a lobby**: a lobby has no table to record
    /// presence on — its connection set *is* the presence — so the caller pushes a `lobby`
    /// frame instead, which is how the lobby's connected dots light up and go out.
    pub(crate) async fn set_connected(
        &self,
        room: &Arc<Room>,
        seat: SeatId,
        connected: bool,
    ) -> bool {
        let mut table = room.table.lock().await;
        let Table { state, dirty, .. } = &mut *table;
        let Some(state) = state.as_mut() else {
            return false;
        };
        let count = room.seat_connection_count(seat);
        // `register` runs before this, `unregister` before it too: so "connected" means the
        // seat just went from 0 to 1, and "disconnected" means it has none left.
        let transition = if connected { count == 1 } else { count == 0 };
        if !transition {
            return true;
        }
        match engine::set_connected(state, seat, connected, Utc::now()) {
            Ok(changes) => {
                *dirty = true;
                fan_out(room, state, &changes);
            }
            Err(err) => {
                tracing::debug!(room = room.id, seat, error = %err, "presence update refused");
            }
        }
        true
    }

    /// Close every socket on a room and forget it. Each connection is told *why* first
    /// ([`ServerMessage::Closed`]); the writer task then closes the socket with
    /// [`CLOSE_ROOM_GONE`], which the SPA reads as "final, don't reconnect".
    pub(crate) fn close_room(&self, room_id: i32, reason: &str) {
        let Some(room) = self.live(room_id) else {
            return;
        };
        // Before it leaves the map, so a handle that finds it missing knows not to put it back.
        room.closed.store(true, Ordering::Release);
        {
            let entries = room.connections.lock().unwrap_or_else(|e| e.into_inner());
            for conn in &entries.entries {
                let _ = conn.tx.send(Outbound::Close(
                    ServerMessage::Closed {
                        reason: reason.to_string(),
                    },
                    CLOSE_ROOM_GONE,
                ));
            }
        }
        self.rooms
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&room_id);
        room.notify();
    }

    /// Test-only: drop a room from the map without touching its sockets, standing in for the
    /// sweeper's eviction (which also wakes the room's waiters) so a test can prove that what
    /// comes back out of `play_rooms.state` is the table that was played.
    #[cfg(test)]
    pub(crate) fn forget(&self, room_id: i32) {
        let removed = self
            .rooms
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&room_id);
        if let Some(room) = removed {
            room.notify();
        }
    }

    /// Test-only: backdate a room's idle clock past [`EVICT_AFTER`], so the next sweep evicts
    /// it if nothing else is using it — the ten minutes a test can't wait.
    #[cfg(test)]
    pub(crate) fn age_for_eviction(&self, room_id: i32) {
        if let Some(room) = self.live(room_id) {
            let mut connections = room.connections.lock().unwrap_or_else(|e| e.into_inner());
            if connections.entries.is_empty() {
                connections.empty_since = Instant::now()
                    .checked_sub(EVICT_AFTER + Duration::from_secs(1))
                    .or(connections.empty_since);
            }
        }
    }

    /// Test-only: whether `room` is the entry the map holds.
    #[cfg(test)]
    pub(crate) fn holds(&self, room: &Arc<Room>) -> bool {
        self.is_live(room)
    }

    /// Close the sockets of one seat (it was removed from the table) without disturbing the
    /// rest of the room.
    pub(crate) fn close_seat(&self, room_id: i32, seat: SeatId, reason: &str) {
        let Some(room) = self.live(room_id) else {
            return;
        };
        {
            let entries = room.connections.lock().unwrap_or_else(|e| e.into_inner());
            for conn in entries.entries.iter().filter(|c| c.seat == Some(seat)) {
                let _ = conn.tx.send(Outbound::Close(
                    ServerMessage::Closed {
                        reason: reason.to_string(),
                    },
                    CLOSE_ROOM_GONE,
                ));
            }
        }
        room.notify();
    }

    /// One sweep: write back every dirty table, then drop the rooms that have been idle for
    /// [`EVICT_AFTER`] (no socket, no assistant waiting, no assistant read or move). Called on
    /// a timer by [`spawn_sweeper`], and directly by tests.
    ///
    /// **A room is evicted only after it has actually been persisted.** A write that fails
    /// leaves the room dirty *and* in the map, so the next tick tries again: dropping it would
    /// throw the live table away in favour of a row that is minutes stale, which is the one
    /// way this debounce could lose a whole game rather than a couple of seconds of one. And
    /// because the write and the removal are separate steps, the removal re-checks under the
    /// map lock: a room whose table lock is held right now (someone is acting), or that is
    /// dirty again, or no longer idle, stays — so nothing applied after the write is dropped.
    pub(crate) async fn sweep(&self, db: &DatabaseConnection) {
        let live: Vec<(i32, Arc<Room>)> = {
            let rooms = self.rooms.lock().unwrap_or_else(|e| e.into_inner());
            rooms.iter().map(|(id, room)| (*id, room.clone())).collect()
        };

        let mut evict = Vec::new();
        for (id, room) in live {
            let idle = room
                .connections
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .idle();

            let mut table = room.table.lock().await;
            let mut persisted = true;
            if table.dirty
                && let Some(state) = table.state.as_ref()
            {
                persisted = persist(db, id, state, state.status).await != Persisted::Failed;
                if persisted {
                    table.dirty = false;
                } else {
                    tracing::warn!(
                        room = id,
                        "play room stayed dirty; keeping it in memory for the next sweep"
                    );
                }
            }
            drop(table);

            if idle && persisted {
                evict.push(id);
            }
        }

        if !evict.is_empty() {
            let mut removed = Vec::new();
            {
                let mut rooms = self.rooms.lock().unwrap_or_else(|e| e.into_inner());
                for id in evict {
                    // Re-check under the map lock. The table lock is only *tried* (never
                    // awaited under the map lock, so the order "table, then map" the assistant
                    // path takes can't deadlock with it): a room being acted on right now, one
                    // made dirty since its write, or one a socket or an assistant used since
                    // the scan stays.
                    let still_idle = rooms.get(&id).is_some_and(|room| {
                        let Ok(table) = room.table.try_lock() else {
                            return false;
                        };
                        !table.dirty
                            && room
                                .connections
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .idle()
                    });
                    if still_idle && let Some(room) = rooms.remove(&id) {
                        removed.push(room);
                    }
                }
            }
            // Wake anything still parked on an evicted room, so it re-reads the live one.
            for room in removed {
                room.notify();
            }
        }
    }
}

/// Apply one action under the table lock the caller holds and send every connection its own
/// patch — the body both [`PlayRegistry::apply_action`] (a socket) and
/// [`PlayRegistry::apply_for_caller`] (an assistant seat) run, so there is one choke point.
/// Answers the private `peek`, for the caller to deliver to whoever asked, and the move's
/// [`Changes`](engine::Changes) — for an assistant, turned into its own patch exactly as a
/// socket's is (`view::patch_for`), never read off the state.
fn apply_and_fan_out(
    room: &Room,
    state: &mut RoomState,
    rng: &mut Option<PlayRng>,
    dirty: &mut bool,
    actor: SeatId,
    action: Action,
) -> Result<(Option<Peek>, engine::Changes), ActionError> {
    let rng = rng.get_or_insert_with(PlayRng::from_entropy);
    let outcome = engine::apply(state, actor, action, rng, Utc::now())?;
    *dirty = true;
    fan_out(room, state, &outcome.changes);
    Ok((outcome.peek, outcome.changes))
}

/// Send every connection its own patch for `changes` (built per viewer by `view::patch_for`)
/// and wake the assistant waiters. Called with the table lock held, so patches stay ordered.
fn fan_out(room: &Room, state: &RoomState, changes: &engine::Changes) {
    {
        let entries = room.connections.lock().unwrap_or_else(|e| e.into_inner());
        for conn in &entries.entries {
            let patch = view::patch_for(state, changes, conn.seat);
            let _ = conn
                .tx
                .send(Outbound::Frame(ServerMessage::Patch { patch }));
        }
    }
    room.notify();
}

/// Show an assistant seat as present when the table says nobody is there — one
/// `engine::set_connected(true)` (a version, a patch, a "connected" line), and only on that
/// 0 → 1 edge, so repeated calls cost nothing. A seat with a live socket is never an assistant
/// seat (its token is never shown), so this and the socket path never count the same seat.
fn mark_present_locked(room: &Room, state: &mut RoomState, dirty: &mut bool, seat: SeatId) {
    let absent = state
        .seats
        .iter()
        .any(|s| s.id == seat && s.is_assistant && s.connections == 0);
    if !absent {
        return;
    }
    if let Ok(changes) = engine::set_connected(state, seat, true, Utc::now()) {
        *dirty = true;
        fan_out(room, state, &changes);
    }
}

/// What a write-back did.
#[derive(Debug, PartialEq, Eq)]
enum Persisted {
    /// The row now holds the table.
    Written,
    /// The row no longer exists (the room was deleted): there is nothing to keep it for, so
    /// the sweeper may drop it rather than retrying a write that can never land.
    RowGone,
    /// The write failed; the live table is the only copy.
    Failed,
}

/// Write one table back to its row, answering what happened. A failure is logged rather than
/// fatal — the live table is still correct — but it is *reported*, because the caller's next
/// move depends on it: the sweeper keeps the room dirty and in memory, and `start` refuses to
/// install a table whose `playing` status never reached the row.
async fn persist(
    db: &DatabaseConnection,
    room_id: i32,
    state: &RoomState,
    status: RoomStatus,
) -> Persisted {
    let json = match serde_json::to_string(state) {
        Ok(json) => json,
        Err(err) => {
            tracing::warn!(room = room_id, error = %err, "failed to serialize play room state");
            return Persisted::Failed;
        }
    };
    let update = play_room::ActiveModel {
        id: Set(room_id),
        state: Set(Some(json)),
        status: Set(status.as_str().to_string()),
        updated_at: Set(Utc::now()),
        ..Default::default()
    };
    match update.update(db).await {
        Ok(_) => Persisted::Written,
        Err(sea_orm::DbErr::RecordNotUpdated) => {
            tracing::debug!(
                room = room_id,
                "play room row is gone; nothing to write back"
            );
            Persisted::RowGone
        }
        Err(err) => {
            tracing::warn!(room = room_id, error = %err, "failed to persist play room state");
            Persisted::Failed
        }
    }
}

/// Touch a room's `updated_at` (the listing's sort key) after a REST write that changed its
/// seats rather than its table.
pub(crate) async fn touch_room<C: sea_orm::ConnectionTrait>(
    db: &C,
    room_id: i32,
) -> Result<(), AppError> {
    use sea_orm::{ColumnTrait, QueryFilter};
    PlayRoom::update_many()
        .col_expr(
            play_room::Column::UpdatedAt,
            sea_orm::sea_query::Expr::value(Utc::now()),
        )
        .filter(play_room::Column::Id.eq(room_id))
        .exec(db)
        .await?;
    Ok(())
}

/// The persistence + eviction loop. Started from [`crate::tasks::start`] rather than wired
/// into the router, so it is not part of the request path and does not run in the drained
/// maintenance router.
pub fn spawn_sweeper(registry: Arc<PlayRegistry>, db: DatabaseConnection) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(SWEEP_INTERVAL);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticker.tick().await;
            registry.sweep(&db).await;
        }
    });
}

#[cfg(test)]
mod wait_tests;
