//! The **draft table** — a booster draft against server-side bots.
//!
//! `/api/tools/{game}/draft/...`. The user picks a draftable booster product, sits at a table
//! of 2–8 seats (seat 0 theirs, the rest bots), and picks pack by pack; the pure engine in
//! [`crate::draft`] does the passing, the rounds and the bots' picks. A finished draft can be
//! saved as a deck (the one clone seam, `decks::insert_deck_with_cards`) and played at the
//! online table — its seats' auto-built decks are a fourth play-deck source
//! (`play::LoadDeckRequest::Draft`, resolved through [`deck::draft_seat_deck_for`]), which is
//! how the MCP assistant seat sits down with a bot's deck. There is no server-side *play*
//! bot: the opponent at the table is the user's assistant.
//!
//! The load-bearing rules (`docs/invariants.md` § "Tools: the draft table"):
//!
//! - **Session-only.** Every route takes [`SessionUser`] — a draft is an interactive SPA
//!   feature like the play host's routes, so an API key or OAuth token is a 403 and the
//!   routes are out of OpenAPI. A session is the caller's own: [`load_session`] first, a
//!   foreign or unknown id is one 404.
//! - **The packs come from the opener** (`catalog::product_draft_packs`, the `/open` engine,
//!   bounds and all) and are a pure function of `(product, seed, players × packs)`; nothing
//!   about the deal is client-supplied but the seed. Booster row ids are never stored — card
//!   ids are, internal in the state column and external on the wire.
//! - **Hidden information.** While drafting, the view carries the user's own pack and picks
//!   and, per bot, only a name and a pick count — never a bot's picks, pack or deck. Those
//!   appear once the draft is `complete`.
//! - **One pick per pick number.** A pick names the session's current `pick_number` and is
//!   one compare-and-swap `UPDATE … WHERE pick_number = ? AND status = 'drafting'`, so two
//!   racing picks can't both apply (the loser is a 409) and a stale tab can't pick twice.
//!
//! [`SessionUser`]: crate::auth::extractor::SessionUser

use sea_orm::prelude::DateTimeUtc;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde::{Deserialize, Serialize};

use crate::entities::draft_session;
use crate::entities::prelude::DraftSession;
use crate::error::AppError;
use crate::handlers::shared::CardResponse;
use crate::state::AppState;

pub(crate) mod deck;
pub(crate) mod pick;
mod products;
mod sessions;
mod view;

pub use deck::save_draft_deck;
pub use pick::pick_card;
pub use products::list_draft_products;
pub use sessions::{delete_draft, get_draft, list_drafts, start_draft};

// ---------- Vocabularies & bounds ----------

/// A draft still being picked.
pub(crate) const STATUS_DRAFTING: &str = "drafting";
/// A finished draft — every pack drained.
pub(crate) const STATUS_COMPLETE: &str = "complete";

pub(crate) const MIN_PLAYERS: u32 = 2;
pub(crate) const MAX_PLAYERS: u32 = 8;
pub(crate) const DEFAULT_PLAYERS: u32 = 8;
pub(crate) const MIN_PACKS: u32 = 1;
pub(crate) const MAX_PACKS: u32 = 6;
pub(crate) const DEFAULT_PACKS: u32 = 3;
/// Drafts a user keeps per game, drafting and complete alike; the next is a 422 until one is
/// deleted.
pub(crate) const MAX_SESSIONS_PER_GAME: u64 = 20;

/// The display name of bot seat `seat` (1-based seats; seat 0 is the user).
pub(crate) fn bot_name(seat: usize) -> String {
    format!("Bot {seat}")
}

// ---------- Request DTOs ----------

/// Body of `POST /api/tools/{game}/draft/start`.
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct StartDraftRequest {
    /// A draftable product's id (from `…/draft/products`).
    pub product_id: String,
    /// Seats at the table, yours included (2–8, default 8).
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub players: Option<u32>,
    /// Packs each seat opens — the rounds (1–6, default 3).
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub packs_per_player: Option<u32>,
    /// The opener seed; omitted = a random one. The same seed deals the same packs.
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub seed: Option<u32>,
}

/// Body of `POST …/draft/sessions/{id}/pick`.
#[derive(Debug, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DraftPickRequest {
    /// The session's current `pick_number` — a stale one is a 409.
    pub pick_number: u32,
    /// The card's position in the current `pack`.
    pub index: u32,
}

/// Body of `POST …/draft/sessions/{id}/deck`.
#[derive(Debug, Default, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SaveDraftDeckRequest {
    /// The deck's name (1–200 characters). Omitted = `"<product> draft"`.
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub name: Option<String>,
    /// Put the auto-built 40 in `Mainboard` (and the rest in `Pool`). Default false: every
    /// pick in `Pool`, the deck left to build.
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub auto_build: Option<bool>,
}

// ---------- Response DTOs ----------

/// A card at the draft table.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DraftCardView {
    pub card: CardResponse,
    /// Dealt off a foil sheet.
    pub foil: bool,
}

/// Basic lands of one colour in an auto-built deck.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DraftBasicLands {
    /// `W` / `U` / `B` / `R` / `G`.
    pub color: String,
    /// `Plains` / `Island` / `Swamp` / `Mountain` / `Forest`.
    pub name: String,
    pub count: u32,
}

/// A seat's auto-built 40-card deck, in outline.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DraftDeckSummary {
    /// The colours it plays, WUBRG order.
    pub colors: Vec<String>,
    /// Positions in the seat's `picks` of the spells it plays, in pick order.
    pub main: Vec<u32>,
    pub spells: u32,
    pub lands: u32,
    pub basics: Vec<DraftBasicLands>,
    /// Picks left out (the sideboard).
    pub sideboard: u32,
}

/// A bot's seat. Its picks and deck are hidden while the draft is running.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DraftBotSeat {
    /// 1-based seat number (0 is you); packs pass left = to the next seat number.
    pub seat: u32,
    pub name: String,
    pub pick_count: u32,
    /// Null while drafting.
    pub picks: Option<Vec<DraftCardView>>,
    /// Null while drafting.
    pub deck: Option<DraftDeckSummary>,
}

/// One draft as its owner sees it.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DraftSessionView {
    pub id: i32,
    pub game: String,
    pub product_id: String,
    pub product_name: String,
    pub seed: u32,
    pub players: u32,
    pub packs_per_player: u32,
    /// `drafting` or `complete`.
    pub status: String,
    /// 1-based round (= pack number).
    pub round: u32,
    /// Your next pick, 1-based across the whole draft — send it back with the pick.
    pub pick_number: u32,
    /// Your next pick within this round, 1-based.
    pub pick_in_round: u32,
    /// Where packs go this round: `left` (to the next seat) or `right`.
    pub passing: String,
    /// The pack in front of you (empty once complete).
    pub pack: Vec<DraftCardView>,
    /// What you've picked, in order.
    pub picks: Vec<DraftCardView>,
    /// Your picks auto-built into a 40-card deck — once complete, else null.
    pub deck: Option<DraftDeckSummary>,
    pub bots: Vec<DraftBotSeat>,
    /// The deck this draft was last saved as (null if never, or since deleted).
    pub deck_id: Option<i32>,
    pub created_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
}

/// One row of the caller's draft list.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DraftSessionSummary {
    pub id: i32,
    pub product_id: String,
    pub product_name: String,
    pub players: u32,
    pub packs_per_player: u32,
    pub status: String,
    pub round: u32,
    /// Your next pick across the whole draft, 1-based.
    pub pick_number: u32,
    /// Your next pick within this round, 1-based (what the session's header shows).
    pub pick_in_round: u32,
    /// The deck this draft was last saved as (null if never, or since deleted).
    pub deck_id: Option<i32>,
    pub created_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
}

/// `GET …/draft/sessions`.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct DraftSessionList {
    pub data: Vec<DraftSessionSummary>,
}

// ---------- Shared helpers ----------

/// Load a draft by id, proving it is `user_id`'s for `game`. Unknown, foreign or another
/// game's = one **404** (never 403), so the ids are no existence oracle.
pub(crate) async fn load_session(
    state: &AppState,
    user_id: i32,
    game: &str,
    session_id: i32,
) -> Result<draft_session::Model, AppError> {
    DraftSession::find_by_id(session_id)
        .filter(draft_session::Column::UserId.eq(user_id))
        .filter(draft_session::Column::Game.eq(game))
        .one(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound("draft not found".to_string()))
}

/// A stored unsigned column back to its wire width (stored values are always in range).
pub(crate) fn unsigned(value: i32) -> u32 {
    u32::try_from(value).unwrap_or(0)
}
