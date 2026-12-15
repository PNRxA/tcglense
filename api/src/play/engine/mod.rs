//! The reducer: `apply` one seat's [`Action`] to a [`RoomState`], answering with what
//! changed (so the socket layer can patch every viewer) and, for the two look-at-your-library
//! actions, a private [`Peek`] for the actor alone.
//!
//! Rules of the road (the engine enforces *ownership and shape*, never Magic's rules):
//!
//! - A seat acts only on cards it **controls**. Hand / library / graveyard / exile / command
//!   / sideboard are always controlled by their owner; a battlefield card by its `controller`.
//!   The one widening: a **face-down card in exile** answers to its owner *and* to its
//!   `visible_to` seat — the one seat that may look at it (`move_card` / `move_library_card`
//!   with `face_down` into exile set it to the actor, `move_from_library` face down into exile
//!   to nobody, `let_look` hands it on, turning the card face up or moving it out of exile
//!   ends it).
//! - The **sideboard** is hidden like a hand but never revealed: another seat's sideboard card
//!   answers `NoSuchCard` to every action, exactly like an id that never existed. Its owner
//!   moves cards out of it with plain `MoveCard`; into it goes only a card the actor **owns**
//!   that is not a token (`NotSideboardable` otherwise). Nothing else applies there (no tap,
//!   counter, commander cast, face, reveal, attachment, copy or change of control —
//!   `WrongZone`; a move out of it takes `face` like a hand card's, a move into it lands on
//!   face 0, its counters cleared like every zone change), and draws, shuffles, mulligans and
//!   library reads never touch it.
//! - A seat changes only its **own** life, counters, commander damage taken and seat flags.
//!   The table-wide designations (the monarch, the initiative) are *taken* by the actor and
//!   given up only by their holder; day/night any seat in the game may set. A seat that
//!   concedes leaves the designations it held unclaimed (nothing passes automatically).
//! - `start`, `set_active`, `end_game` are host-only, and the last two stay open to a host
//!   who is out; `set_active` never hands the turn to an out seat. `concede` with one seat
//!   left finishes the game with that seat as winner; otherwise, from the active seat, it
//!   passes the turn on to the next seat still in (the same walk as `pass_turn`).
//! - A change that changes nothing (a `delta` the clamp swallows whole — a decrement at zero
//!   or the floor, an increment at the ceiling — or a set to the value already held) is
//!   refused with an `Invalid` that says why, in the arm itself ("life is already at its
//!   maximum", "that counter is already at zero", "it is already day", …) rather than logged
//!   as a change that didn't happen.
//! - Every successful call bumps `state.version` by exactly one and (except
//!   `set_position`, and `toggle_face` on a card the table can't read — a private read whose
//!   every line would say the hidden card is double-faced) appends one log line, so the
//!   socket's patch stream is a total order.
//!   A batch (`move_cards`, `tap_cards`, `counter_cards`) is one call: every id validated
//!   before anything changes, one version, one log line.
//! - A token (`def.is_token`) leaving the battlefield is deleted (`Changes::removed`).
//! - Moving a card onto the battlefield untaps it, clears `attached_to` on it and on
//!   anything attached to it, and (unless `face_down` says otherwise) turns it face up on
//!   face 0 (or the `face` a `move_card` names); moving it off the battlefield does the
//!   same reset and puts its `x`/`y` back to the centre (0.5 — a stale position would
//!   fingerprint the card wherever it goes next). Every other zone change lands a card on
//!   face 0 too (a card turned over in hand doesn't show its back in a graveyard, or get
//!   drawn on it). Cards attached to a card
//!   that leaves the battlefield are detached (they stay where they are).
//! - Ordered zones: `placement` `Top` (default) inserts at index 0, `Bottom` pushes,
//!   `FromTop(n)` inserts at `n - 1` (1-based; clamped to the bottom; 0 or past
//!   `MAX_DECK_CARDS` refused by both move doors). `library[0]` / `graveyard[0]` are the
//!   tops. `hand` appends at the end.
//! - Bounds: `Draw.n` / `LookTop.n` / `MoveFromLibrary.n` 1..=`MAX_DRAW` (clamped to what is
//!   there), `RevealTop.n` 0..=`MAX_DRAW` (0 stops it), `Mulligan.hand_size`
//!   ≤ `MAX_HAND_SIZE`, `Roll.sides` in 2..=1000 and `Roll.count` 1..=[`MAX_DICE`],
//!   `RandomFromHand.count` 1..=[`MAX_RANDOM_CARDS`], `RandomCard.cards` ≤
//!   [`MAX_RANDOM_CANDIDATES`], `Chat.text` 1..=`MAX_CHAT` chars after
//!   trim, `Counter.name` 1..=`MAX_COUNTER_NAME` (a name new on the card also no control
//!   character, ≤ 48 bytes, and at most `MAX_CARD_COUNTERS` names a card),
//!   `CreateToken.count` 1..=20 (its text fields and colour letters bounded in
//!   `cards::create_token`; a seat's live tokens, copies included, ≤ [`MAX_SEAT_TOKENS`]),
//!   `x`/`y` clamped into
//!   0.0..=1.0. **Every `delta`** — `Life`, `PlayerCounter`, `CommanderDamage`, `Counter`,
//!   `CommanderCast` — is non-zero and ±[`MAX_LIFE_DELTA`], checked by [`valid_delta`]
//!   *before* any arithmetic; totals then saturate and clamp (life into `MIN_LIFE..=MAX_LIFE`,
//!   commander casts into `0..=MAX_COMMANDER_CASTS`, every other total into `0..=MAX_TOTAL`),
//!   so an `i32::MIN` / `i32::MAX` input can neither panic nor wrap. **A change that leaves its
//!   total where it was** (a `-1` at zero, a `+1` at a cap) is refused — its arm's own
//!   "already at …" `Invalid`, no version, no log line — as is a designation / flag /
//!   day-night set to what it already is, or a `let_look` to the seat that already may look.
//! - Counters live only on cards in a **public** zone (battlefield, graveyard, exile, command)
//!   and are cleared by **every** zone change (CR 400.7: a card that changes zones is a new
//!   object) — so no card in a hand or a library ever carries one. A **face-down card in
//!   exile** carries none either: turning one down (`set_face_down`, or a move that leaves it
//!   face down in exile) clears them, and `counter` / `commander_cast` refuse it before
//!   looking at the card — `WrongZone` to its owner and its `visible_to` seat, `NotYourCard`
//!   to everyone else. `commander_casts` is not a counter and survives every move and every
//!   re-mint (`library::rekey` moves the whole instance).
//!
//! The log is third-person and leak-free: a card nobody was shown is "a card" (hand →
//! library, library → hand, anything going face down — onto the battlefield or into exile), a
//! draw says how many rather than what, and `look_top` / `search_library` say only that they happened — the cards
//! themselves ride the private [`Outcome::peek`]. **One hidden-label helper**: a line that
//! names a card is built by `log::hidden_label` (the card where it sits) or
//! `log::move_label` (the card crossing zones) — never by formatting `def.name` in an arm,
//! so the next action cannot open a hole the two helpers closed. `cards::reveal` and
//! `hand::reveal_hand` are the deliberate exceptions, and only in the direction that makes
//! the cards public (`hand::show_hand`, a show to one seat, never names a card).
//!
//! A card leaving a hand — any move, a mulligan — goes through `table::conceal`, which ends
//! both its public reveal and its show to particular seats (`shown_to`) at once; so does
//! every card of a conceding seat's hand (it stays in the hand, hidden again — an out seat
//! can't act to stop a reveal).
//!
//! The library is the one zone a client can address without being able to read it, so
//! `MoveLibraryCard` / `ReorderTop` / `BottomRandom` are restricted to the ids a peek
//! actually showed the actor (`SeatState::peeked`, kept by `table`'s `set_peeked` /
//! `clear_peeked` / `forget_peeked`) or that the actor shows the whole table
//! (`view::shown_top`); anything else answers `NoSuchCard`, exactly as a made-up id does.
//! `MoveFromLibrary` needs no id at all — it takes the top or bottom n blind — and
//! `RevealTop` / `KeepTopRevealed` show the top in place (see [`library`]): what the table sees
//! of a library is derived by `view::shown_top`, and `apply` normalises the one-shot reveal
//! and patches every card that came into or out of view after every action.
//!
//! `CardId`s never change, except through **one re-mint mechanism** ([`Remint`] in
//! [`Changes::reminted`]) wherever an id the table knew could follow a card somewhere it must
//! not be followed:
//! - **every action that randomises a library's order re-mints the ids it randomises**
//!   (`library::remint` — `Shuffle` / `Mulligan` the whole library, `BottomRandom` the cards
//!   it moves), so an id the table knew (a revealed top, a hand card, a public card put into
//!   the library) cannot be followed through the randomisation;
//! - a card going **face down out of a hidden zone** (a library outside its shown top, an
//!   unrevealed hand, a sideboard) — the table may have seen it under that id before;
//! - a **face-down card** (exile or battlefield) going back into a hand, a library or a
//!   sideboard — every seat held its scrubbed id, which would otherwise name it later.
//!
//! The old id reaches only the viewers who could hold it ([`Remint::held_by`]); the new id
//! never rides `removed`. Both face-down directions are decided in the one move body,
//! `moves::relocate`.
//!
//! Pure: no I/O, no clocks (`now` is passed in), randomness through [`PlayRng`]. Every random
//! *outcome* — a roll, a coin, the at-random picks — is drawn here and logged as one
//! [`LogKind::Random`] line the whole table reads; nothing about a draw comes from, or goes
//! back privately to, a client.
//!
//! The reducer is split by what an action touches: [`moves`] (zones, the library and the
//! two private peeks), [`library`] (the no-look library moves and the revealed top),
//! [`cards`] (a permanent's tap / counters / faces / attachments /
//! control, and minting tokens), [`hand`] (revealing a hand to the table, showing hand cards
//! to one seat), [`players`] (life, counters, the turn, dice, chat and the two endings),
//! [`random`] (the at-random picks: cards from the actor's hand, a card from a public zone, a
//! player), [`batch`] (the many-card twins of a move, a tap and a counter — one action, all or
//! nothing, over the single actions' own bodies), with [`table`] holding the shared lookups and
//! [`log`] the phrasing. This
//! file keeps the vocabulary ([`Changes`], [`ActionError`], [`Outcome`]), the lifecycle
//! (`new_room_state` / `new_seat_state` / `start_game` / `set_connected`) and the dispatch.

mod batch;
mod cards;
mod hand;
mod layout;
#[cfg(test)]
mod layout_tests;
mod library;
mod log;
mod moves;
mod players;
mod random;
mod table;

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};

#[cfg(test)]
pub(crate) use crate::play::engine::hand::MAX_REVEAL_NAMES;
use crate::play::engine::log::{push_log, settle_log};
use crate::play::engine::table::{seat_pos, turn_order};
use crate::play::rng::PlayRng;
use crate::play::types::{
    Action, CardDef, CardId, CardInstance, LogKind, MIN_PLAYERS, Peek, Phase, RoomState,
    RoomStatus, SeatId, SeatState, TableState, TurnState, Zone,
};

/// The opening hand every seat is dealt by [`start_game`].
pub const STARTING_HAND: u32 = 7;
/// How many copies one `create_token` may mint.
pub const MAX_TOKEN_COUNT: u32 = 20;
/// How many live tokens (copies included) one seat may own on the table at once — the deck
/// cap (400) whatever the seat brought, so a seat's cards on the table are at most double the
/// deck cap: tokens are deleted when they leave the battlefield, so this bounds how many a
/// seat can hold at once, which the per-action [`MAX_TOKEN_COUNT`] alone does not. (A battlefield past `MAX_BATCH_CARDS` is still possible
/// — deck cards and tokens together — which is why the SPA chunks whole-zone verbs.)
pub const MAX_SEAT_TOKENS: usize = crate::play::types::MAX_DECK_CARDS;
/// Bounds on a seat's life total and on one `life` step.
pub const MIN_LIFE: i32 = -999;
pub const MAX_LIFE: i32 = 9999;
pub const MAX_LIFE_DELTA: i32 = 1000;
/// The ceiling every other running total shares (player counters, commander damage taken,
/// counters on a card); they floor at zero instead of [`MIN_LIFE`].
pub const MAX_TOTAL: i32 = MAX_LIFE;
/// Bounds on a `roll`.
pub const MIN_DIE_SIDES: u32 = 2;
pub const MAX_DIE_SIDES: u32 = 1000;
/// How many dice one `roll` may throw.
pub const MAX_DICE: u32 = 20;
/// How many cards one `random_from_hand` may pick (then clamped to the hand).
pub const MAX_RANDOM_CARDS: u32 = 20;
/// How many candidate ids one `random_card` may propose.
pub const MAX_RANDOM_CANDIDATES: usize = 100;

/// Is this a `delta` a client may send? Every step — life, player counters, commander
/// damage, counters on a card — is checked with this **before any arithmetic**: `i32::MIN`
/// panics on `.abs()`, and an unbounded step added to a stored total overflows. With the
/// step bounded, the totals only have to saturate and clamp.
pub(super) fn valid_delta(delta: i32) -> bool {
    delta != 0 && (-MAX_LIFE_DELTA..=MAX_LIFE_DELTA).contains(&delta)
}

/// What one applied action touched — the socket layer turns this into per-viewer patches.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// Cards whose instance changed (moved, tapped, countered, …) or were created.
    pub cards: BTreeSet<CardId>,
    /// Cards that no longer exist (tokens that left the battlefield). **Never** a re-minted
    /// card's old id — that rides [`Changes::reminted`], so `view::patch_for` can tell it only
    /// to the viewers who could hold it.
    pub removed: BTreeSet<CardId>,
    /// Cards re-keyed under a fresh id by this action (see [`Remint`]). A new id is in
    /// `cards` when some viewer may see the card where it landed (a hand, a face-down arrival),
    /// never otherwise (a card re-minted inside a library).
    pub reminted: Vec<Remint>,
    /// Seats whose snapshot changed (zones, life, counters, connection …).
    pub seats: BTreeSet<SeatId>,
    /// Index into `state.log` of the first entry this action appended (`state.log.len()`
    /// when it appended none). The log is capped, so this is computed *after* trimming.
    pub log_from: usize,
    /// Changed cards (in `cards`) whose id only some seats may hear about — a hand card that
    /// was shown privately and is no longer visible to them. For a card listed here that a
    /// viewer can't see, `view::patch_for` puts it in `removed` only for the seats listed (the
    /// only viewers that could have held it) and tells every other viewer **nothing** — not
    /// even the id, which would say *which* hand card was shown. A `show_hand` lists every card
    /// it changed under its one seat; a `concede` lists each card of the conceding hand that was
    /// shown to seats but never revealed to the table, under those seats. A re-minted card's
    /// **old** id may be listed too (`moves::relocate`: a privately shown hand card going face
    /// down): those seats then hear the old id in `removed` besides [`Remint::held_by`].
    pub private_to: BTreeMap<CardId, BTreeSet<SeatId>>,
    /// Changed cards (in `cards`) whose change only a viewer who may read the card
    /// (`view::sees_def`) can see — `cards::toggle_face` turning a card the table can't read
    /// (an unrevealed hand card, a face-down permanent). `view::patch_for` sends such a card
    /// to those viewers and tells every other viewer **nothing** about it: not its id in
    /// `removed` (a hand id they once saw land there would say *which* card was turned), and
    /// not an unchanged scrubbed view in `cards` either (that would say which face-down
    /// permanent was turned — and, since a client offers the verb only for a card with a
    /// back, that it is double-faced). Only for a change that leaves every non-reader's view
    /// of the card exactly as it was, so skipping it loses them nothing.
    pub readers_only: BTreeSet<CardId>,
}

/// One card re-keyed under a fresh id — the one re-mint mechanism: a library randomised
/// (`library::remint`), a hidden card going face down, or a face-down card going back into
/// a hidden zone (`moves::relocate`) — so the id the table knew it by can't name it later.
///
/// `old` is gone from the room (and from `Changes::cards`). `held_by` says whose view could
/// still hold `old`; `view::patch_for` sends `old` in `removed` only to those viewers, and
/// never sends `new` in `removed` (a viewer that may not see the new card is told nothing
/// about it), so no patch links the two ids for anyone who did not already know the card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Remint {
    pub old: CardId,
    pub new: CardId,
    pub held_by: HeldBy,
}

/// Whose view could hold a re-minted card's old id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeldBy {
    /// Every viewer, spectators included: a shown library top, a face-down card (exile or
    /// battlefield — its scrubbed id was on every table), a card an action moved into the
    /// library and re-minted in the same breath (a mulligan's old hand: every viewer's patch
    /// of its draw already carried the id).
    Everyone,
    /// One seat — the owner of a card that went face down out of a hidden zone (its hand,
    /// its sideboard, a peek of its library).
    Seat(SeatId),
    /// No viewer: a library card nobody was shown (a shuffle's unseen cards). Nothing is
    /// sent; the record only keeps the mechanism whole.
    Nobody,
}

impl HeldBy {
    /// Does `viewer`'s view hold the old id?
    pub fn includes(self, viewer: Option<SeatId>) -> bool {
        match self {
            HeldBy::Everyone => true,
            HeldBy::Seat(seat) => viewer == Some(seat),
            HeldBy::Nobody => false,
        }
    }
}

/// Why an action was refused. `code()` is the wire `error.code`; `Display` is the message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActionError {
    NotPlaying,
    NotLobby,
    HostOnly,
    NoSuchSeat,
    NoSuchCard,
    NotYourCard,
    WrongZone,
    SeatOut,
    /// `start` with a seat that has no deck (names the seat).
    NoDeck(String),
    TooFewSeats,
    Invalid(&'static str),
    /// A `MoveCard` into the sideboard of a card that may not go there (a token, or a card
    /// the actor controls but does not own) — names why.
    NotSideboardable(&'static str),
}

impl ActionError {
    pub fn code(&self) -> &'static str {
        match self {
            ActionError::NotPlaying => "not_playing",
            ActionError::NotLobby => "not_lobby",
            ActionError::HostOnly => "host_only",
            ActionError::NoSuchSeat => "no_such_seat",
            ActionError::NoSuchCard => "no_such_card",
            ActionError::NotYourCard => "not_your_card",
            ActionError::WrongZone => "wrong_zone",
            ActionError::SeatOut => "seat_out",
            ActionError::NoDeck(_) => "no_deck",
            ActionError::TooFewSeats => "too_few_seats",
            ActionError::Invalid(_) => "invalid",
            ActionError::NotSideboardable(_) => "not_sideboardable",
        }
    }
}

impl std::fmt::Display for ActionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ActionError::NotPlaying => write!(f, "the game is not in progress"),
            ActionError::NotLobby => write!(f, "the game has already started"),
            ActionError::HostOnly => write!(f, "only the host can do that"),
            ActionError::NoSuchSeat => write!(f, "no such seat"),
            ActionError::NoSuchCard => write!(f, "no such card"),
            ActionError::NotYourCard => write!(f, "you don't control that card"),
            ActionError::WrongZone => write!(f, "that card isn't in a zone this applies to"),
            ActionError::SeatOut => write!(f, "you are out of the game"),
            ActionError::NoDeck(name) => write!(f, "{name} has no deck loaded"),
            ActionError::TooFewSeats => write!(f, "at least two seats are needed"),
            ActionError::Invalid(why) => write!(f, "{why}"),
            ActionError::NotSideboardable(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for ActionError {}

/// What `apply` produced.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub changes: Changes,
    /// Only for `look_top` / `search_library`, and only for the actor.
    pub peek: Option<Peek>,
}

/// A fresh lobby-state room (version 0, `Lobby`, no cards, turn 0 with no active seat).
pub fn new_room_state(format: &str, starting_life: i32, seats: Vec<SeatState>) -> RoomState {
    RoomState {
        version: 0,
        status: RoomStatus::Lobby,
        format: format.to_string(),
        starting_life,
        seats,
        cards: BTreeMap::new(),
        turn: TurnState {
            number: 0,
            active_seat: None,
            phase: Phase::Untap,
        },
        table: TableState::default(),
        log: Vec::new(),
        next_log_id: 1,
        winner: None,
    }
}

/// A seat with its deck loaded, before the game starts (zones empty, life = starting life).
pub fn new_seat_state(
    id: SeatId,
    seat_index: i32,
    name: String,
    is_host: bool,
    deck: Vec<CardDef>,
    deck_name: Option<String>,
    starting_life: i32,
) -> SeatState {
    SeatState {
        id,
        seat_index,
        name,
        is_host,
        is_assistant: false,
        deck,
        deck_name,
        life: starting_life,
        counters: BTreeMap::new(),
        commander_damage: BTreeMap::new(),
        out: false,
        flags: BTreeSet::new(),
        peeked: Vec::new(),
        revealed_top: Vec::new(),
        keeps_top_revealed: false,
        connections: 0,
        library: Vec::new(),
        hand: Vec::new(),
        battlefield: Vec::new(),
        graveyard: Vec::new(),
        exile: Vec::new(),
        command: Vec::new(),
        sideboard: Vec::new(),
    }
}

/// Lobby → playing: every seat needs a non-empty `deck` (else `NoDeck(name)`), at least two
/// seats (`TooFewSeats`), status must be `Lobby` (`NotLobby`). Builds every card instance
/// (commanders and companions → command zone, sideboard cards → the hidden sideboard in deck
/// order, everything else → library), shuffles each library, draws 7
/// (or the whole library if smaller), picks a random starting seat, sets turn 1 / `Untap`,
/// logs "game started", and bumps the version. `SeatState::deck` is left in place (it is
/// the record of what was loaded); the seated instances' `def.is_sideboard` is cleared.
pub fn start_game(
    state: &mut RoomState,
    rng: &mut PlayRng,
    now: DateTime<Utc>,
) -> Result<Changes, ActionError> {
    if state.status != RoomStatus::Lobby {
        return Err(ActionError::NotLobby);
    }
    if (state.seats.len() as i32) < MIN_PLAYERS {
        return Err(ActionError::TooFewSeats);
    }
    if let Some(seat) = state.seats.iter().find(|s| s.deck.is_empty()) {
        return Err(ActionError::NoDeck(seat.name.clone()));
    }

    let log_len = state.log.len();
    let mut changes = Changes::default();

    for index in 0..state.seats.len() {
        let seat_id = state.seats[index].id;
        let deck = state.seats[index].deck.clone();
        let mut library = Vec::with_capacity(deck.len());
        let mut command = Vec::new();
        let mut sideboard = Vec::new();
        for mut def in deck {
            let id = rng.card_id(&state.cards);
            // A companion is in the command zone in every format (public, not a commander); a
            // sideboard card starts outside the game. Neither is shuffled into the library.
            let zone = if def.is_commander || def.is_companion {
                Zone::Command
            } else if def.is_sideboard {
                Zone::Sideboard
            } else {
                Zone::Library
            };
            // Provenance is load-time only: the zone above is all it decides. A table card
            // never carries it, so a sideboard card that is later revealed or reaches a public
            // zone has the same def as a main-deck copy (the stored `SeatState::deck` keeps it).
            def.is_sideboard = false;
            let instance = CardInstance {
                id,
                def,
                owner: seat_id,
                controller: seat_id,
                zone,
                tapped: false,
                face_down: false,
                face_index: 0,
                revealed: false,
                shown_to: Vec::new(),
                counters: BTreeMap::new(),
                x: 0.5,
                y: 0.5,
                attached_to: None,
                power_toughness: None,
                visible_to: None,
                commander_casts: 0,
            };
            state.cards.insert(id, instance);
            changes.cards.insert(id);
            match zone {
                Zone::Command => command.push(id),
                Zone::Sideboard => sideboard.push(id),
                _ => library.push(id),
            }
        }
        rng.shuffle(&mut library);

        let hand_size = (STARTING_HAND as usize).min(library.len());
        let hand: Vec<CardId> = library.drain(0..hand_size).collect();
        for id in &hand {
            if let Some(card) = state.cards.get_mut(id) {
                card.zone = Zone::Hand;
            }
        }

        let seat = &mut state.seats[index];
        seat.library = library;
        seat.hand = hand;
        seat.command = command;
        seat.sideboard = sideboard;
        // A new game owes nothing to an old one's designations.
        seat.flags.clear();
        changes.seats.insert(seat_id);
    }

    let order = turn_order(state);
    let pick = rng.below(order.len() as u32) as usize;
    let first = state.seats[order[pick]].id;
    let first_name = state.seats[order[pick]].name.clone();

    state.status = RoomStatus::Playing;
    state.turn = TurnState {
        number: 1,
        active_seat: Some(first),
        phase: Phase::Untap,
    };
    state.winner = None;
    state.table = TableState::default();
    push_log(
        state,
        now,
        LogKind::System,
        None,
        format!("Game started — {first_name} goes first"),
    );
    state.version = state.version.wrapping_add(1);
    changes.log_from = settle_log(state, log_len);
    Ok(changes)
}

/// Apply one action by `actor`. Refuses everything but `Chat` unless `status == Playing`
/// (`NotPlaying`); refuses everything but `Chat` from a seat that is `out` (`SeatOut`) —
/// except that an out **host** keeps exactly its two table powers, `SetActive` and
/// `EndGame` (still `Playing` only), so a host's concession never strands the table.
/// On `Ok` the version has been bumped and the log appended; on `Err` the state is
/// untouched.
pub fn apply(
    state: &mut RoomState,
    actor: SeatId,
    action: Action,
    rng: &mut PlayRng,
    now: DateTime<Utc>,
) -> Result<Outcome, ActionError> {
    let pos = seat_pos(state, actor).ok_or(ActionError::NoSuchSeat)?;
    if !matches!(action, Action::Chat { .. }) {
        if !is_playing(state) {
            return Err(ActionError::NotPlaying);
        }
        // The host's two table powers outlive the host's own game: an out host can still
        // hand the turn on or end the game, or a table whose host conceded is stranded.
        let host_power = state.seats[pos].is_host
            && matches!(action, Action::SetActive { .. } | Action::EndGame { .. });
        if state.seats[pos].out && !host_power {
            return Err(ActionError::SeatOut);
        }
    }

    let log_len = state.log.len();
    let mut changes = Changes::default();
    let shown_before = library::shown_tops(state);
    let peek = dispatch(state, actor, action, rng, now, &mut changes)?;
    // What the table sees of each library is derived (`view::shown_top`); keep the one-shot
    // reveals honest whatever the action did, and patch every card that came into or went out
    // of view.
    library::normalise_reveals(state);
    library::note_shown(&shown_before, &library::shown_tops(state), &mut changes);

    state.version = state.version.wrapping_add(1);
    changes.log_from = settle_log(state, log_len);
    Ok(Outcome { changes, peek })
}

/// A socket came or went for `seat`: adjusts `connections` (saturating at 0), logs a
/// system line only on the 0↔1 transitions, bumps the version. `Err(NoSuchSeat)` for an
/// unknown seat. Works in every status (the lobby shows presence too).
pub fn set_connected(
    state: &mut RoomState,
    seat: SeatId,
    connected: bool,
    now: DateTime<Utc>,
) -> Result<Changes, ActionError> {
    let pos = seat_pos(state, seat).ok_or(ActionError::NoSuchSeat)?;
    let log_len = state.log.len();
    let before = state.seats[pos].connections;
    let after = if connected {
        before.saturating_add(1)
    } else {
        before.saturating_sub(1)
    };
    state.seats[pos].connections = after;
    let name = state.seats[pos].name.clone();

    let mut changes = Changes::default();
    changes.seats.insert(seat);
    if before == 0 && after > 0 {
        push_log(
            state,
            now,
            LogKind::System,
            Some(seat),
            format!("{name} connected"),
        );
    } else if before > 0 && after == 0 {
        push_log(
            state,
            now,
            LogKind::System,
            Some(seat),
            format!("{name} disconnected"),
        );
    }
    state.version = state.version.wrapping_add(1);
    changes.log_from = settle_log(state, log_len);
    Ok(changes)
}

/// Whether the game accepts table actions.
pub fn is_playing(state: &RoomState) -> bool {
    state.status == RoomStatus::Playing
}

// ---------- The dispatch ----------

/// One action to the module that owns it. Every arm answers `Ok(None)` unless it is one of
/// the two library reads, whose private [`Peek`] rides back to the actor alone.
fn dispatch(
    state: &mut RoomState,
    actor: SeatId,
    action: Action,
    rng: &mut PlayRng,
    now: DateTime<Utc>,
    changes: &mut Changes,
) -> Result<Option<Peek>, ActionError> {
    match action {
        Action::Draw { n } => moves::draw(state, actor, n, now, changes).map(|()| None),
        Action::Shuffle => moves::shuffle(state, actor, rng, now, changes).map(|()| None),
        Action::Mulligan { hand_size } => {
            moves::mulligan(state, actor, hand_size, rng, now, changes).map(|()| None)
        }
        Action::MoveCard {
            card,
            zone,
            placement,
            x,
            y,
            face_down,
            face,
        } => moves::move_card(
            state, actor, card, zone, placement, x, y, face_down, face, rng, now, changes,
        )
        .map(|()| None),
        Action::MoveLibraryCard {
            card,
            zone,
            placement,
            x,
            y,
            face_down,
        } => moves::move_library_card(
            state, actor, card, zone, placement, x, y, face_down, rng, now, changes,
        )
        .map(|()| None),
        Action::ReorderTop { cards } => {
            moves::reorder_top(state, actor, cards, now, changes).map(|()| None)
        }
        Action::BottomRandom { cards } => {
            moves::bottom_random(state, actor, cards, rng, now, changes).map(|()| None)
        }
        Action::MoveFromLibrary {
            n,
            zone,
            from,
            face_down,
        } => library::move_from_library(state, actor, n, zone, from, face_down, rng, now, changes)
            .map(|()| None),
        Action::RevealTop { n } => {
            library::reveal_top(state, actor, n, now, changes).map(|()| None)
        }
        Action::KeepTopRevealed { on } => {
            library::keep_top_revealed(state, actor, on, now, changes).map(|()| None)
        }
        Action::LookTop { n } => moves::look_top(state, actor, n, now).map(Some),
        Action::SearchLibrary => moves::search_library(state, actor, now).map(Some),

        Action::SetPosition { card, x, y } => {
            cards::set_position(state, actor, card, x, y, changes).map(|()| None)
        }
        Action::Tap { card, tapped } => {
            cards::tap(state, actor, card, tapped, now, changes).map(|()| None)
        }
        Action::UntapAll => cards::untap_all(state, actor, now, changes).map(|()| None),
        Action::ToggleFace { card } => {
            cards::toggle_face(state, actor, card, now, changes).map(|()| None)
        }
        Action::SetFaceDown { card, face_down } => {
            cards::set_face_down(state, actor, card, face_down, now, changes).map(|()| None)
        }
        Action::LetLook { card, seat } => {
            cards::let_look(state, actor, card, seat, now, changes).map(|()| None)
        }
        Action::Counter { card, name, delta } => {
            cards::counter(state, actor, card, name, delta, now, changes).map(|()| None)
        }
        Action::CommanderCast { card, delta } => {
            cards::commander_cast(state, actor, card, delta, now, changes).map(|()| None)
        }
        Action::Reveal { card, revealed } => {
            cards::reveal(state, actor, card, revealed, now, changes).map(|()| None)
        }
        Action::RevealHand { revealed } => {
            hand::reveal_hand(state, actor, revealed, now, changes).map(|()| None)
        }
        Action::ShowHand { seat, cards, shown } => {
            hand::show_hand(state, actor, seat, cards, shown, now, changes).map(|()| None)
        }
        Action::Attach { card, to } => {
            cards::attach(state, actor, card, to, now, changes).map(|()| None)
        }
        Action::TakeControl { card, x, y } => {
            cards::take_control(state, actor, card, x, y, now, changes).map(|()| None)
        }
        Action::GiveControl { card, to } => {
            cards::give_control(state, actor, card, to, now, changes).map(|()| None)
        }
        Action::CreateToken {
            name,
            card_id,
            type_line,
            power_toughness,
            colors,
            x,
            y,
            count,
        } => cards::create_token(
            state,
            actor,
            name,
            card_id,
            type_line,
            power_toughness,
            colors,
            x,
            y,
            count,
            rng,
            now,
            changes,
        )
        .map(|()| None),
        Action::CloneCard { card } => {
            cards::clone_card(state, actor, card, rng, now, changes).map(|()| None)
        }

        Action::Life { delta } => players::life(state, actor, delta, now, changes).map(|()| None),
        Action::PlayerCounter { name, delta } => {
            players::player_counter(state, actor, name, delta, now, changes).map(|()| None)
        }
        Action::CommanderDamage { from_seat, delta } => {
            players::commander_damage(state, actor, from_seat, delta, now, changes).map(|()| None)
        }
        Action::SetDesignation { designation, held } => {
            players::set_designation(state, actor, designation, held, now).map(|()| None)
        }
        Action::SetSeatFlag { flag, on } => {
            players::set_seat_flag(state, actor, flag, on, now, changes).map(|()| None)
        }
        Action::SetDayNight { value } => {
            players::set_day_night(state, actor, value, now).map(|()| None)
        }
        Action::PassTurn => players::pass_turn(state, actor, now).map(|()| None),
        Action::SetPhase { phase } => players::set_phase(state, actor, phase, now).map(|()| None),
        Action::SetActive { seat } => players::set_active(state, actor, seat, now).map(|()| None),
        Action::Roll { sides, count } => {
            players::roll(state, actor, sides, count, rng, now).map(|()| None)
        }
        Action::FlipCoin => players::flip_coin(state, actor, rng, now).map(|()| None),
        Action::RandomFromHand { count, outcome } => {
            random::random_from_hand(state, actor, count, outcome, rng, now, changes).map(|()| None)
        }
        Action::RandomCard { seat, zone, cards } => {
            random::random_card(state, actor, seat, zone, cards, rng, now).map(|()| None)
        }
        Action::RandomPlayer { opponent } => {
            random::random_player(state, actor, opponent, rng, now).map(|()| None)
        }
        Action::Chat { text } => players::chat(state, actor, text, now).map(|()| None),
        Action::Concede => players::concede(state, actor, now, changes).map(|()| None),
        Action::EndGame { winner } => players::end_game(state, actor, winner, now).map(|()| None),

        Action::MoveCards {
            cards,
            zone,
            placement,
            face_down,
        } => batch::move_cards(
            state, actor, cards, zone, placement, face_down, rng, now, changes,
        )
        .map(|()| None),
        Action::TapCards { cards, tapped } => {
            batch::tap_cards(state, actor, cards, tapped, now, changes).map(|()| None)
        }
        Action::CounterCards { cards, name, delta } => {
            batch::counter_cards(state, actor, cards, name, delta, now, changes).map(|()| None)
        }
        Action::RedrawHand { n } => {
            moves::redraw_hand(state, actor, n, rng, now, changes).map(|()| None)
        }
    }
}
