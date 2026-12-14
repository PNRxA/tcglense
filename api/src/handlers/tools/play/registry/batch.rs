//! An assistant seat's **batch** of moves: several engine [`Action`]s from one MCP call,
//! applied in order under **one** table lock — each through the same [`apply_and_fan_out`] a
//! socket's move runs, so each still bumps the version by exactly one, writes its own log line
//! and reaches every socket as its own per-viewer patch. The engine and the sockets see nothing
//! new: a batch is only "the same choke point, several times, without letting go of the lock".
//!
//! **Why batch at all.** An assistant pays for every round trip by re-reading its whole
//! context, so a turn's cost is the number of calls, not their size: casting one spell is five
//! taps, the move and a chat, and starting a turn is an untap, a draw and a phase change. One
//! call for each is the difference between a playable game and a ruinous one.
//!
//! **Not atomic, on purpose.** The engine is not transactional, and every move must reach the
//! sockets as its own versioned patch the moment it is applied. So a batch **stops at the first
//! move the engine refuses** and keeps the moves before it — the same "no call is atomic as a
//! whole" stance the deck tools take — and says which move it stopped at
//! ([`CallerBatch::refused`]). Only a batch whose **first** move is refused changes nothing at
//! all (not even presence): that is the one case answered as an error.

use std::sync::Arc;

use crate::play::engine::ActionError;
use crate::play::types::{Action, Patch, Peek, SeatId, Snapshot};
use crate::play::view;

use super::{Adopted, CallerError, PlayRegistry, Room, Table, apply_and_fan_out};
use super::{CallerMove, mark_present_locked};

/// What an assistant's batch answers its request with — all of it as the acting seat may see
/// it, built under the table lock through `view.rs` with the actor as viewer: the table after
/// the last applied move (and after the presence mark, so its version is the final one), each
/// applied move's own per-viewer [`Patch`] in order (taken right after that move, before any
/// presence mark — the filter its socket would have got), the private peek when the last
/// applied move produced one, and where the batch stopped if the engine refused a move.
#[derive(Debug)]
pub(crate) struct CallerBatch {
    pub snapshot: Snapshot,
    /// One per applied move, in order — never empty (a batch whose first move is refused is
    /// an `Err`).
    pub patches: Vec<Patch>,
    pub peek: Option<Peek>,
    /// The 0-based index of the move the engine refused, and why: that move and every one
    /// after it were **not** applied; the ones before it were.
    pub refused: Option<(usize, ActionError)>,
}

/// A single move's answer is a batch of one that was not refused.
impl From<CallerMove> for CallerBatch {
    fn from(moved: CallerMove) -> Self {
        CallerBatch {
            snapshot: moved.snapshot,
            patches: vec![moved.patch],
            peek: moved.peek,
            refused: None,
        }
    }
}

impl PlayRegistry {
    /// Apply `actions` for the assistant seat `actor`, in order, under one table lock, each
    /// through [`apply_and_fan_out`] (the choke point every socket move takes), stopping at the
    /// first one the engine refuses — see the module docs.
    ///
    /// The handle is re-validated under the table lock first ([`adopt`](Self::adopt)), exactly
    /// as for a single move, so the batch lands on the live table the sweeper persists and
    /// never on an evicted orphan, and the idle clock restarts. The seat is marked present
    /// once, **after** the moves, and only when at least one was accepted — so a batch whose
    /// first move is refused changes nothing at all, and is answered as that move's
    /// [`CallerError::Action`].
    ///
    /// Before anything is applied the seat's move meter (the socket's own bucket, 20 a second,
    /// bursts of 40) is charged one token per move for the **whole** batch; when it can't
    /// cover them the call is [`CallerError::TooFast`] and nothing is applied — so batching
    /// saves an assistant round trips, never rate.
    pub(crate) async fn apply_batch_for_caller(
        &self,
        room: &Arc<Room>,
        actor: SeatId,
        actions: Vec<Action>,
    ) -> Result<CallerBatch, CallerError> {
        if actions.is_empty() {
            // The tools refuse an empty batch before they get here; an empty one is no move.
            return Err(CallerError::Action(ActionError::Invalid("no move to make")));
        }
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
            // The seat's move meter, one token a move, for the whole batch before any of it:
            // a batch saves round trips, never rate — and is never half-applied for it.
            if !room.take_moves(actor, actions.len()) {
                return Err(CallerError::TooFast);
            }
            let mut patches = Vec::with_capacity(actions.len());
            let mut peek = None;
            let mut refused = None;
            for (index, action) in actions.into_iter().enumerate() {
                match apply_and_fan_out(&room, state, rng, dirty, actor, action) {
                    Ok((move_peek, changes)) => {
                        // This move's own patch, before the next move (or the presence mark)
                        // adds a version of its own.
                        patches.push(view::patch_for(state, &changes, Some(actor)));
                        peek = move_peek;
                    }
                    // Nothing applied yet: nothing changed, not even presence.
                    Err(err) if index == 0 => return Err(CallerError::Action(err)),
                    Err(err) => {
                        refused = Some((index, err));
                        break;
                    }
                }
            }
            mark_present_locked(&room, state, dirty, actor);
            return Ok(CallerBatch {
                snapshot: view::snapshot_for(state, Some(actor)),
                patches,
                peek,
                refused,
            });
        }
    }

    /// [`apply_action`](Self::apply_action) for the one actor with no socket: an **assistant
    /// seat** playing over MCP. The same choke point — the engine applies it, the version
    /// bumps by one and every connected socket gets its own per-viewer patch — but the private
    /// `peek` answer goes back to the **calling request** instead of a connection, and so do
    /// the table as `actor` now sees it and the move's own patch for `actor` ([`CallerMove`],
    /// both built under the same lock, through `view.rs`, with `actor` as the viewer — never
    /// anyone else's view).
    ///
    /// A batch of one ([`apply_batch_for_caller`](Self::apply_batch_for_caller)), so the
    /// re-validation, the presence mark and "a refused move changes nothing at all" are one
    /// body for both.
    pub(crate) async fn apply_for_caller(
        &self,
        room: &Arc<Room>,
        actor: SeatId,
        action: Action,
    ) -> Result<CallerMove, CallerError> {
        let batch = self
            .apply_batch_for_caller(room, actor, vec![action])
            .await?;
        // A batch of one that was not refused applied exactly that one move.
        let patch =
            batch
                .patches
                .into_iter()
                .next()
                .ok_or(CallerError::Action(ActionError::Invalid(
                    "the move was not applied",
                )))?;
        Ok(CallerMove {
            snapshot: batch.snapshot,
            peek: batch.peek,
            patch,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::play::engine;
    use crate::play::rng::PlayRng;
    use crate::play::types::{CardDef, CardFace, Phase, RoomState, ServerMessage, Zone};
    use chrono::Utc;

    use super::super::Outbound;

    const HUMAN: SeatId = 10;
    const ASSISTANT: SeatId = 11;

    fn def(name: &str) -> CardDef {
        CardDef {
            card_id: Some(format!("ext-{name}")),
            game: "mtg".to_string(),
            name: name.to_string(),
            faces: vec![CardFace {
                name: name.to_string(),
                mana_cost: None,
                type_line: Some("Artifact".to_string()),
                oracle_text: None,
                power: None,
                toughness: None,
                loyalty: None,
            }],
            back_image: false,
            has_image: true,
            colors: Vec::new(),
            cmc: Some(1.0),
            is_commander: false,
            is_token: false,
            is_companion: false,
            is_sideboard: false,
        }
    }

    fn started() -> RoomState {
        let seats = [HUMAN, ASSISTANT]
            .iter()
            .enumerate()
            .map(|(index, id)| {
                let mut seat = engine::new_seat_state(
                    *id,
                    index as i32,
                    format!("Seat {id}"),
                    *id == HUMAN,
                    (0..20).map(|n| def(&format!("Card {id}-{n}"))).collect(),
                    None,
                    20,
                );
                seat.is_assistant = *id == ASSISTANT;
                seat
            })
            .collect();
        let mut state = engine::new_room_state("constructed", 20, seats);
        engine::start_game(&mut state, &mut PlayRng::seeded(5), Utc::now()).expect("start");
        state.turn.active_seat = Some(ASSISTANT);
        state.turn.phase = Phase::Main1;
        state
    }

    fn live_room() -> (PlayRegistry, Arc<Room>) {
        let registry = PlayRegistry::default();
        let room = Arc::new(Room::new(1, Some(started())));
        registry
            .rooms
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(1, room.clone());
        (registry, room)
    }

    async fn version(room: &Room) -> u32 {
        room.table.lock().await.state.as_ref().unwrap().version
    }

    async fn hand_of_assistant(room: &Room) -> Vec<u32> {
        let table = room.table.lock().await;
        let state = table.state.as_ref().unwrap();
        state
            .seats
            .iter()
            .find(|s| s.id == ASSISTANT)
            .unwrap()
            .hand
            .clone()
    }

    fn to_battlefield(card: u32) -> Action {
        Action::MoveCard {
            card,
            zone: Zone::Battlefield,
            placement: None,
            x: None,
            y: None,
            face_down: None,
            face: None,
        }
    }

    #[tokio::test]
    async fn every_move_is_its_own_version_and_its_own_patch_to_every_socket() {
        let (registry, room) = live_room();
        let (_, _conn, mut rx) = registry.register(&room, Some(HUMAN));
        let before = version(&room).await;
        let hand = hand_of_assistant(&room).await;
        let batch = registry
            .apply_batch_for_caller(
                &room,
                ASSISTANT,
                vec![
                    to_battlefield(hand[0]),
                    Action::Tap {
                        card: hand[0],
                        tapped: true,
                    },
                    Action::Chat {
                        text: "go".to_string(),
                    },
                ],
            )
            .await
            .expect("applied");
        assert!(batch.refused.is_none());
        assert_eq!(batch.patches.len(), 3);
        // Three moves, three versions, in order — then the presence mark's own.
        let versions: Vec<u32> = batch.patches.iter().map(|p| p.version).collect();
        assert_eq!(versions, [before + 1, before + 2, before + 3]);
        assert_eq!(batch.snapshot.version, before + 4);
        // The user's socket got each move as its own patch, in order (and the presence one).
        let mut seen = Vec::new();
        while let Ok(frame) = rx.try_recv() {
            if let Outbound::Frame(ServerMessage::Patch { patch }) = frame {
                seen.push(patch.version);
            }
        }
        assert_eq!(seen, [before + 1, before + 2, before + 3, before + 4]);
    }

    #[tokio::test]
    async fn a_batch_stops_at_the_first_refused_move_and_keeps_the_ones_before() {
        let (registry, room) = live_room();
        let before = version(&room).await;
        let hand = hand_of_assistant(&room).await;
        let batch = registry
            .apply_batch_for_caller(
                &room,
                ASSISTANT,
                vec![
                    to_battlefield(hand[0]),
                    // No such card: refused.
                    Action::Tap {
                        card: 999_999,
                        tapped: true,
                    },
                    // Never reached.
                    to_battlefield(hand[1]),
                ],
            )
            .await
            .expect("the first move applied");
        assert_eq!(batch.patches.len(), 1);
        let (index, err) = batch.refused.expect("stopped");
        assert_eq!(index, 1);
        assert_eq!(err.code(), "no_such_card");
        // The first move and the presence mark; the third move never ran.
        assert_eq!(version(&room).await, before + 2);
        assert!(hand_of_assistant(&room).await.contains(&hand[1]));
    }

    #[tokio::test]
    async fn a_batch_whose_first_move_is_refused_changes_nothing_at_all() {
        let (registry, room) = live_room();
        let before = version(&room).await;
        let hand = hand_of_assistant(&room).await;
        let err = registry
            .apply_batch_for_caller(
                &room,
                ASSISTANT,
                vec![
                    Action::Tap {
                        card: 999_999,
                        tapped: true,
                    },
                    to_battlefield(hand[0]),
                ],
            )
            .await
            .expect_err("refused");
        assert!(matches!(err, CallerError::Action(ActionError::NoSuchCard)));
        // Not even presence: the version is where it was.
        assert_eq!(version(&room).await, before);
    }

    fn chats(n: usize) -> Vec<Action> {
        (0..n)
            .map(|i| Action::Chat {
                text: format!("line {i}"),
            })
            .collect()
    }

    #[tokio::test(start_paused = true)]
    async fn the_seat_moves_no_faster_than_a_socket_whatever_the_batching() {
        let (registry, room) = live_room();
        // Two full batches spend the burst of forty…
        for _ in 0..2 {
            registry
                .apply_batch_for_caller(&room, ASSISTANT, chats(20))
                .await
                .expect("within the burst");
        }
        let before = version(&room).await;
        // …so a third at once is refused whole, nothing applied — a single move too.
        let err = registry
            .apply_batch_for_caller(&room, ASSISTANT, chats(20))
            .await
            .expect_err("over the burst");
        assert!(matches!(err, CallerError::TooFast));
        assert!(matches!(
            registry
                .apply_for_caller(&room, ASSISTANT, chats(1).remove(0))
                .await,
            Err(CallerError::TooFast)
        ));
        assert_eq!(version(&room).await, before);
        // A second later the meter has refilled twenty: the batch goes through.
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        let batch = registry
            .apply_batch_for_caller(&room, ASSISTANT, chats(20))
            .await
            .expect("refilled");
        assert_eq!(batch.patches.len(), 20);
        // The meter is the seat's: the user's own moves are the socket's business.
        registry
            .apply_action(&room, 0, HUMAN, chats(1).remove(0))
            .await
            .expect("not metered here");
    }
}
