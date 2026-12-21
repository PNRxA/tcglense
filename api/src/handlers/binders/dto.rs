//! The binder wire shapes: the list header, the detail (header + every slot + a summary),
//! the slot, and the request bodies. Collection-derived fields (`missing_from_collection`,
//! `missing_count`, `fillable_count`) are `Option`s that are **`null` on every public read** —
//! the public mirror (`handlers::sharing::binders`) never reads the owner's collection at all.

use sea_orm::prelude::DateTimeUtc;
use serde::{Deserialize, Serialize};

use crate::handlers::shared::CardResponse;

use super::import::ImportBinderRequest;

// ---------- Response DTOs ----------

/// A card in a binder's list tile: a filled cover pocket, or — when the cover is empty — one
/// of the first few filled page slots (by position).
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct BinderPreviewCard {
    pub position: i32,
    pub foil: bool,
    pub card: CardResponse,
}

/// A binder header, for the binder list (and the public binder list).
///
/// `card_count` counts every filled slot (one slot = one copy), a slot whose catalog card is
/// gone included; `value_usd` folds the priced slots at their finish (regular at `usd`, foil
/// at `usd_foil`) and is **`null` when nothing in the binder is priced** — never `"0.00"`.
/// `preview` is for a tile: when any cover pocket is filled, **every filled cover pocket** in
/// cover order (`-1`, `-2`, …; ≤ 12); otherwise the first four filled page slots in position
/// order. Slots whose catalog card is gone are never previewed.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export, rename = "Binder"))]
pub struct BinderResponse {
    pub id: i32,
    /// Game slug — carried so the (cross-game) public list can build per-binder links.
    pub game: String,
    pub name: String,
    pub description: Option<String>,
    /// Cover colour, `#rrggbb` lowercase.
    pub color: String,
    /// Slot rows per page (`1..=6`).
    pub rows: i32,
    /// Slot columns per page (`1..=6`).
    pub cols: i32,
    /// Display pockets on the front cover (`0..=12`, `0` = no cover page). Cover pockets are
    /// positions `-1..=-cover_slots` (`-1` the first).
    pub cover_slots: i32,
    /// Whether the slots are copies of the owner's collection (fixed at creation).
    pub linked: bool,
    pub is_public: bool,
    pub card_count: i64,
    pub value_usd: Option<String>,
    pub preview: Vec<BinderPreviewCard>,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: DateTimeUtc,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: DateTimeUtc,
}

/// One filled slot of a binder: one physical copy at `position` — a 0-based page slot (its
/// page is `position / (rows * cols)`), or a **cover pocket** when negative (`-1` is the first
/// of the binder's `cover_slots`, `-cover_slots` the last). A cover copy is a full copy:
/// counted, valued and (linked) allocated like any other.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct BinderSlot {
    pub position: i32,
    pub foil: bool,
    /// The card, or **`null`** when its catalog row is gone (a re-import) — the slot is still
    /// listed and removable.
    pub card: Option<CardResponse>,
    /// The copy's price at its finish (`usd`, or `usd_foil` for a foil), 2-dp USD; `null`
    /// when that finish is unpriced or the card is gone.
    pub price_usd: Option<String>,
    /// Linked binders only: whether this copy is **not** covered by the owner's collection —
    /// the owner's linked binders hold more copies of this printing and finish than the
    /// collection does, and this slot is one of the excess (the most recently placed copies
    /// are the covered ones, so a copy just placed never reads missing). Always `false` in a
    /// standalone binder; **`null` on a public read** (the owner's collection is never
    /// exposed).
    pub missing_from_collection: Option<bool>,
}

/// A binder's aggregates.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct BinderSummary {
    /// Filled slots (copies), orphaned slots included.
    pub card_count: i64,
    /// Every priced slot at its finish, 2-dp USD; `null` when nothing is priced.
    pub value_usd: Option<String>,
    /// Slots with no price at their finish (or no card) — while non-zero `value_usd` is a
    /// floor.
    pub unpriced_count: i64,
    /// Slots flagged `missing_from_collection` (always `0` for a standalone binder); `null` on
    /// a public read.
    pub missing_count: Option<i64>,
    /// Reserved (empty) slots listed in `reserved` — never copies, so never in `card_count`
    /// or the value; `null` on a public read.
    pub reserved_count: Option<i64>,
    /// What the gaps are worth: one copy of each reserved slot listed in `reserved`, each at
    /// its card's cheapest non-etched finish (the lower of `usd` and `usd_foil`), 2-dp USD —
    /// whether or not the collection could fill it. Never part of `value_usd`. `null` when no
    /// listed gap is priced (never `"0.00"`), and on a public read.
    pub reserved_value_usd: Option<String>,
    /// Reserved slots listed in `reserved` whose card has neither a `usd` nor a `usd_foil`
    /// price — while non-zero `reserved_value_usd` is a floor; `null` on a public read.
    pub reserved_unpriced_count: Option<i64>,
    /// Reserved slots that `POST …/reservations/fill` would fill right now from the owner's
    /// free copies (the `reserved` entries with a `fill_copy`) — the same planner, a dry run.
    /// Always `0` for a standalone binder; `null` on a public read.
    pub fillable_count: Option<i64>,
}

/// A reserved, empty slot: a gap for a printing the owner doesn't have yet — left by a
/// set/product import or reserved by hand (`POST …/reservations`). Not a copy — it counts toward nothing but itself, and the first copy of that
/// printing placed without a position (or any card placed or moved onto it) takes it.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct BinderReservedSlot {
    /// A 0-based page slot, or a cover pocket (`-1..=-cover_slots`) reserved by hand.
    pub position: i32,
    /// The printing the slot waits for.
    pub card: CardResponse,
    /// The copy filling the reserved slots from the collection (`POST …/reservations/fill`)
    /// would place here right now — a free copy of this printing, or of its grid row (a held
    /// foil-★ for its base), that the owner's linked binders don't already hold. `null` when
    /// the collection has none free, and always in a standalone binder.
    pub fill_copy: Option<BinderFillCopy>,
}

/// One copy a reserved slot's fill would place: the printing (a card's external id, as
/// `PlaceBinderCardItem.card_id` takes it — it may differ from the slot's own card) and its
/// finish.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct BinderFillCopy {
    pub card_id: String,
    pub foil: bool,
}

/// The full single-binder view: header, the owner's handle (null until a username is set),
/// the summary and every filled slot ordered ascending by position — so the cover pockets
/// (negative) come first, the **last** pocket first; key slots by `position`. Bounded by the
/// slot caps, so it is returned whole.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct BinderDetail {
    pub id: i32,
    pub game: String,
    pub name: String,
    pub description: Option<String>,
    pub color: String,
    pub rows: i32,
    pub cols: i32,
    /// Display pockets on the front cover (`0..=12`, `0` = no cover page); cover pockets are
    /// positions `-1..=-cover_slots`.
    pub cover_slots: i32,
    pub linked: bool,
    pub is_public: bool,
    /// The owner's public handle (`alice-0001`), or null until they set a username.
    pub handle: Option<String>,
    pub summary: BinderSummary,
    pub slots: Vec<BinderSlot>,
    /// The owner's reserved (empty) slots by position — **always empty on a public read**
    /// (in a linked binder a gap says what the owner lacks). A reservation whose catalog card
    /// is gone is left out (it still holds its slot until cleared).
    pub reserved: Vec<BinderReservedSlot>,
    #[schema(value_type = String, format = DateTime)]
    pub created_at: DateTimeUtc,
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: DateTimeUtc,
}

/// The result of placing cards: the slots filled (in request order), how many copies were
/// added to the collection to cover them (`0` unless `add_to_collection` was set and needed),
/// and the binder as it now stands.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct PlaceBinderCardsResponse {
    pub positions: Vec<i32>,
    pub added_to_collection: i64,
    pub binder: BinderDetail,
}

/// The result of filling a binder's reserved slots from the collection: the slots filled (in
/// display order — cover pockets first, `-1`, `-2`, …, then page slots ascending), how many reserved slots remain, and the binder as it now stands. Nothing is
/// ever added to the collection, so there is no `added_to_collection`.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct FillBinderReservationsResponse {
    /// Reserved slots filled (`positions.len()`); `0` when nothing was fillable.
    pub filled: i64,
    /// Reserved slots left (`binder.summary.reserved_count`).
    pub remaining: i64,
    pub positions: Vec<i32>,
    pub binder: BinderDetail,
}

/// The result of adding a binder's gaps to the wish list
/// (`POST …/reservations/wishlist`): for each printing with gaps to buy (every reserved slot
/// whose card still exists, minus — in a linked binder — the ones the collection can fill now),
/// the wish list is raised to want **at least** that many copies of it (regular and foil
/// together), the shortfall added as regular copies. Repeating it adds nothing.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct BinderGapsToWishlistResponse {
    /// Copies added to the wish list (all regular).
    pub added: i64,
    /// Distinct printings whose wanted count rose.
    pub cards_added: i64,
    /// Gap copies the wish list already wanted, so nothing was added for them.
    pub already_wanted: i64,
    /// Gaps left out because the collection can fill them now (`POST …/reservations/fill`);
    /// always `0` in a standalone binder.
    pub skipped_fillable: i64,
}

/// The result of reserving slots by hand: the slots reserved (in request order) and the binder
/// as it now stands. A reservation is not a copy, so nothing is ever added to the collection.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ReserveBinderSlotsResponse {
    pub positions: Vec<i32>,
    pub binder: BinderDetail,
}

/// One of the caller's binders holding a card (this exact printing), for the card page's
/// "in your binders" indicator: enough of the binder to name and colour it and derive pages
/// (`position / (rows * cols)` for a page slot; a negative position is a cover pocket), plus the
/// copies by finish and their slots.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct CardBinderRef {
    pub binder_id: i32,
    pub name: String,
    pub color: String,
    pub rows: i32,
    pub cols: i32,
    /// Display pockets on the front cover; cover pockets are positions `-1..=-cover_slots`.
    pub cover_slots: i32,
    pub linked: bool,
    pub is_public: bool,
    /// Regular copies of the printing in the binder.
    pub quantity: i64,
    /// Foil copies of the printing in the binder.
    pub foil_quantity: i64,
    /// The slots holding it, ascending — cover pockets (negative) first.
    pub positions: Vec<i32>,
}

// ---------- Request DTOs ----------

/// Body of `POST /api/binders/{game}`. `linked` is required and can never be changed later.
/// `color` defaults to a neutral grey, `rows`/`cols` to 3, `cover_slots` to 0 (no cover page;
/// `0..=12`); making it public needs a username
/// first (`409`). `import` fills the new binder from a set or a sealed product in the same
/// transaction — a refused import creates nothing.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(deny_unknown_fields)]
pub struct CreateBinderRequest {
    pub name: String,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub description: Option<String>,
    /// `#rrggbb` (any case; stored lowercase).
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub color: Option<String>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub rows: Option<i32>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub cols: Option<i32>,
    /// Display pockets on the front cover, `0..=12` (default `0`, no cover page). Cover
    /// pockets are positions `-1..=-cover_slots`.
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub cover_slots: Option<i32>,
    /// `true`: the slots are copies of your collection. `false`: a standalone list (a buy
    /// list to share) that never touches the collection.
    pub linked: bool,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub is_public: Option<bool>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub import: Option<ImportBinderRequest>,
}

/// Body of `PATCH /api/binders/{game}/{binder_id}`: each field optional (absent = unchanged);
/// a blank `description` clears it. `linked` is not patchable — sending it is a `422` (unknown
/// fields are refused). `cover_slots` may grow freely; shrinking it below a filled or reserved
/// pocket is a `422` (move or remove that card, or clear that reservation, first) — never a
/// silent hide.
#[derive(Debug, Default, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(deny_unknown_fields)]
pub struct UpdateBinderRequest {
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub name: Option<String>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub description: Option<String>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub color: Option<String>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub rows: Option<i32>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub cols: Option<i32>,
    /// Display pockets on the front cover, `0..=12`.
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub cover_slots: Option<i32>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub is_public: Option<bool>,
}

/// One copy to place: a card (external id) of the binder's game, its finish, and optionally
/// the slot — a 0-based page slot, or a cover pocket `-1..=-cover_slots` (absent = the first
/// slot reserved for its printing, cover pockets first, else the lowest free page slot; a
/// position-less copy reaches the cover only through a pocket reserved for it).
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(deny_unknown_fields)]
pub struct PlaceBinderCardItem {
    pub card_id: String,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub foil: Option<bool>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub position: Option<i32>,
}

/// Body of `POST /api/binders/{game}/{binder_id}/cards`: 1–100 copies, placed all or nothing.
/// `add_to_collection` (linked binders only) adds to the collection exactly the copies it
/// can't already cover, instead of refusing with `not_in_collection`.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(deny_unknown_fields)]
pub struct PlaceBinderCardsRequest {
    pub items: Vec<PlaceBinderCardItem>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub add_to_collection: Option<bool>,
    /// `true`: fill reserved gaps only — each copy lands on the first still-unclaimed slot
    /// reserved for its printing (a foil-★ for its base's), never on a free slot. Items may not
    /// carry a `position` (`422`), and an item no reserved slot waits for refuses the whole
    /// request (`422`, code `no_reserved_gap`). Default `false`.
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub reserved_only: Option<bool>,
}

/// One slot to reserve: the card (external id) of the binder's game the gap waits for, and
/// optionally the slot — a 0-based page slot, or a cover pocket `-1..=-cover_slots` (absent =
/// the lowest page slot neither filled nor reserved; never a cover pocket).
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(deny_unknown_fields)]
pub struct ReserveBinderSlotItem {
    pub card_id: String,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub position: Option<i32>,
}

/// Body of `POST /api/binders/{game}/{binder_id}/reservations`: 1–100 slots, reserved all or
/// nothing. Works in a linked and a standalone binder alike — a gap is not a copy.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(deny_unknown_fields)]
pub struct ReserveBinderSlotsRequest {
    pub items: Vec<ReserveBinderSlotItem>,
}

/// Body of `POST /api/binders/{game}/{binder_id}/cards/move`: move the copy at `from` to
/// `to` — swapping with the copy already there, if any. Each is a 0-based page slot or a cover
/// pocket `-1..=-cover_slots`.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(deny_unknown_fields)]
pub struct MoveBinderCardRequest {
    pub from: i32,
    pub to: i32,
}
