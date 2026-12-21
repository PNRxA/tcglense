//! Authenticated, per-user **binders** (`/api/binders/{game}/...`).
//!
//! A binder is a named, coloured grid of card slots — `rows` × `cols` slots per page — that a
//! user fills one copy at a time. It is a **container surface** like decks, not a holdings
//! twin: a user has many binders per game, a slot (`binder_cards`) has no `user_id`, and so
//! every binder-scoped route first proves the binder is the caller's ([`load_binder`] /
//! [`begin_binder_write`]) — a binder that isn't theirs is a `404` (never `403`).
//!
//! **One row per copy per slot.** `position` is a linear 0-based slot index; a page is
//! `position / (rows * cols)`, derived client-side, so re-shaping a binder never rewrites a
//! slot. An optional **cover page** of `cover_slots` (`0..=`[`MAX_BINDER_COVER_SLOTS`])
//! display pockets shares the same address space at **negative** positions — cover pocket
//! `i` (0-based) is `-(i + 1)`, so `-1..=-cover_slots` — and so every position-taking route
//! (place, remove, move/swap, reserve, clear) works on it unchanged. A cover copy is a full
//! copy (counted, valued, allocated like any slot), and a cover pocket can be reserved by
//! explicit position like any slot; a position-less placement reaches the cover only to fill
//! a pocket reserved for that printing, a position-less reserve and an import never (they
//! scan page slots), and shrinking the cover below a filled or reserved pocket is refused
//! under the binder write lock. Two kinds, fixed at creation (`linked` is immutable):
//!
//! - a **linked** binder holds copies of the owner's collection. Placing a copy the
//!   collection can't cover is refused (`422`, code `not_in_collection`) unless the caller
//!   opts in with `add_to_collection`, which adds exactly the uncovered copies through the
//!   collection's own additive engine in the same transaction (see [`allocation`]). Reads are
//!   tolerant: a collection that later shrinks deletes and refuses nothing — the detail flags
//!   the uncovered slots (`missing_from_collection`);
//! - a **standalone** binder (a buy list to share) is any card of the game and never touches
//!   the collection (`add_to_collection` there is a `422`).
//!
//! Every slot write runs in one transaction that **locks the binder row by a write first**
//! ([`begin_binder_write`], the leagues' `begin_league_write` shape), so concurrent placements
//! into one binder serialise on both backends (the "first free slot" can't be handed out
//! twice); a linked placement additionally write-locks the caller's collection rows for the
//! cards it places before reading the allocation (see [`allocation`]).
//!
//! A set or a sealed product's guaranteed contents can be laid out in one request
//! ([`import`] — also on create), optionally leaving **reserved** slots for the cards the
//! owner doesn't have yet; the owner can also reserve a slot by hand ([`reservations`], their
//! own table: a reservation is never a copy). Once the owner has more of those cards, [`fill`]
//! places the collection's free copies into the reserved slots — an import's or a hand-reserved
//! one alike — in one request (linked only; it never adds to the collection) — the owner's
//! detail carries its dry-run count (`summary.fillable_count`). The gaps the collection *can't*
//! fill are the **gaps to buy** ([`gaps`] — one definition): their shopping list
//! (`…/reservations/buy-list`, the shared `BuyList` rows) and adding them to the wish list
//! (`…/reservations/wishlist`, "raise to at least", through the wish list's adjust engine).
//! A placement can also be confined to the reserved gaps (`reserved_only`, code
//! `no_reserved_gap`) — the "scan into this binder's gaps" mode.
//!
//! The page order is re-arranged in one request by [`arrange`]: move a block of pockets (closing
//! up behind it), shift everything after a slot, remove pockets (optionally closing them up)
//! or compact — cards and reserved gaps moving together, each copy keeping its row id, page
//! slots only (never the cover), never touching the collection.
//!
//! Per-binder public sharing (`is_public`, like a deck's) is the read-only mirror in
//! `handlers::sharing::binders`. Every route here is in the router's `private` group
//! (`AuthUser` reads / `WritableUser` writes, `no-store`, the per-user General class — the
//! import, the fill and the gaps' wish-list add `Import`, the import's dry run and the gaps'
//! shopping list `Analytics`). The MCP binder tools (`mcp/tools/binders/`) call the same
//! cores in-process: the list, the owner's detail, the containing lookup (any printing there),
//! the gaps' shopping list, the fill and the wish-list add (both previewable).

use chrono::Utc;
use sea_orm::prelude::DateTimeUtc;
use sea_orm::sea_query::Expr;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseTransaction, EntityTrait, QueryFilter, TransactionTrait,
};

use crate::entities::binder;
use crate::entities::prelude::Binder;
use crate::error::AppError;

pub(crate) mod allocation;
mod arrange;
mod cards;
mod containing;
mod dto;
mod fill;
pub(crate) mod gaps;
mod import;
mod read;
mod reservations;
mod write;

pub use arrange::arrange_binder;
#[cfg(test)]
pub(crate) use arrange::{ArrangeBinderRequest, arrange_request_in};
pub use cards::{move_binder_card, place_binder_cards, remove_binder_card};
pub use containing::binders_containing_card;
pub use dto::{
    BinderDetail, BinderFillCopy, BinderGapsToWishlistResponse, BinderPreviewCard,
    BinderReservedSlot, BinderResponse, BinderSlot, BinderSummary, CardBinderRef,
    CreateBinderRequest, FillBinderReservationsResponse, MoveBinderCardRequest,
    PlaceBinderCardsRequest, PlaceBinderCardsResponse, ReserveBinderSlotsRequest,
    ReserveBinderSlotsResponse, UpdateBinderRequest,
};
pub use fill::fill_binder_reservations;
pub use gaps::{add_binder_gaps_to_wishlist, binder_gaps_buy_list};
pub use import::{import_binder, preview_binder_import};
pub use read::{get_binder, list_binders};
pub use reservations::{clear_binder_reservation, clear_binder_reservations, reserve_binder_slots};
pub use write::{create_binder, delete_binder, update_binder};

// The `#[utoipa::path]`-generated route metadata structs, re-exported so
// `crate::openapi::ApiDoc` can name them at `crate::handlers::binders::__path_<fn>`.
pub use arrange::__path_arrange_binder;
pub use cards::{__path_move_binder_card, __path_place_binder_cards, __path_remove_binder_card};
pub use containing::__path_binders_containing_card;
pub use fill::__path_fill_binder_reservations;
pub use gaps::{__path_add_binder_gaps_to_wishlist, __path_binder_gaps_buy_list};
pub use import::{__path_import_binder, __path_preview_binder_import};
pub use read::{__path_get_binder, __path_list_binders};
pub use reservations::{
    __path_clear_binder_reservation, __path_clear_binder_reservations, __path_reserve_binder_slots,
};
pub use write::{__path_create_binder, __path_delete_binder, __path_update_binder};

// The shaping cores the public mirror (`handlers::sharing::binders`) reads through, so a
// shared binder is the identical query and shape its owner sees — minus the collection — and
// the cores the MCP binder tools (`mcp/tools/binders/`) call: the list's and the detail's, the
// containing lookup (with its match mode), the fill, and the display order they shape the
// detail with (the detail's orphan count rides `binder_detail_with_orphans`, off the wire).
pub(crate) use cards::display_order;
pub(crate) use containing::{BinderCardMatch, BinderWithCard, binders_containing_for};
pub(crate) use fill::fill_reservations_on;
pub(crate) use read::{
    BinderViewer, binder_detail, binder_detail_with_orphans, binder_headers, user_binders,
};

// The gaps-to-buy cores live in `gaps/` (`pub(crate)`), for an in-process caller (an MCP tool)
// as well as the routes: `gaps::gaps_to_buy` (the one definition),
// `gaps::buy_list::binder_gaps_buy_list_for` and `gaps::wishlist::add_gaps_to_wishlist{,_in}`.

// ---------- Limits + defaults ----------

/// Binders per `(user, game)`. Lower than the deck cap (1,000) because each binder can hold
/// [`MAX_BINDER_SLOTS`] rows — this bounds one account at ~108k slot rows per game.
pub(crate) const MAX_BINDERS_PER_GAME: u64 = 100;
/// Page slots per binder: a page slot's `position` is `0..MAX_BINDER_SLOTS`. 30 pages of the
/// largest (6 × 6) page, 120 pages of the default 3 × 3. Cover pockets are not counted here
/// (a binder holds at most `MAX_BINDER_SLOTS + MAX_BINDER_COVER_SLOTS` rows).
pub(crate) const MAX_BINDER_SLOTS: i32 = 1_080;
/// Display pockets a binder's cover page may have: `cover_slots` is `0..=12` (`0` = no
/// cover). Cover pocket `i` (0-based) is `position = -(i + 1)`.
pub(crate) const MAX_BINDER_COVER_SLOTS: i32 = 12;
/// Copies one placement request may carry.
pub(crate) const MAX_PLACE_ITEMS: usize = 100;
/// The page-shape bounds, both dimensions.
pub(crate) const MIN_BINDER_DIM: i32 = 1;
pub(crate) const MAX_BINDER_DIM: i32 = 6;
/// The default page shape.
pub(crate) const DEFAULT_BINDER_DIM: i32 = 3;
/// The default cover colour (a neutral slate grey).
pub(crate) const DEFAULT_BINDER_COLOR: &str = "#64748b";
pub(crate) const MAX_BINDER_NAME: usize = 200;
pub(crate) const MAX_BINDER_DESCRIPTION: usize = 2_000;
/// Page slots a list tile previews when the binder's cover is empty. A binder with any filled
/// cover pocket previews its filled cover pockets instead — all of them (≤
/// [`MAX_BINDER_COVER_SLOTS`]), in cover order (`-1`, `-2`, …).
pub(crate) const BINDER_PREVIEW_CARDS: usize = 4;

// ---------- Shared helpers ----------

/// Load a binder by id, proving it belongs to `user_id` for `game`. A binder that doesn't
/// exist, belongs to another user, or is for another game is a **404** (never 403).
pub(crate) async fn load_binder<C: ConnectionTrait>(
    db: &C,
    user_id: i32,
    game: &str,
    binder_id: i32,
) -> Result<binder::Model, AppError> {
    Binder::find_by_id(binder_id)
        .filter(binder::Column::UserId.eq(user_id))
        .filter(binder::Column::Game.eq(game))
        .one(db)
        .await?
        .ok_or_else(|| AppError::NotFound("binder not found".to_string()))
}

/// Open a binder-slot write: begin a transaction whose **first statement** bumps the binder's
/// `updated_at` (filtered on the owner and game), so the binder row is write-locked — a
/// Postgres row lock / SQLite's writer lock — before anything is read, then load it through
/// that transaction. Concurrent writers to one binder queue here, so the slot reads that
/// follow (free slots, occupancy) are their own. A foreign/unknown binder is the 404, nothing
/// written. On a caller's open transaction (an MCP preview) the "transaction" is a savepoint
/// under it, so the write stays the caller's to discard.
pub(crate) async fn begin_binder_write<C: TransactionTrait>(
    db: &C,
    user_id: i32,
    game: &str,
    binder_id: i32,
    now: DateTimeUtc,
) -> Result<(DatabaseTransaction, binder::Model), AppError> {
    let txn = db.begin().await?;
    let locked = Binder::update_many()
        .col_expr(binder::Column::UpdatedAt, Expr::value(now))
        .filter(binder::Column::Id.eq(binder_id))
        .filter(binder::Column::UserId.eq(user_id))
        .filter(binder::Column::Game.eq(game))
        .exec(&txn)
        .await?;
    if locked.rows_affected == 0 {
        return Err(AppError::NotFound("binder not found".to_string()));
    }
    let binder = load_binder(&txn, user_id, game, binder_id).await?;
    Ok((txn, binder))
}

/// Validate and normalise a cover colour: exactly `#` + six hex digits, stored lowercase.
pub(crate) fn validate_color(value: &str) -> Result<String, AppError> {
    let value = value.trim();
    let valid = value.len() == 7
        && value.starts_with('#')
        && value[1..].chars().all(|c| c.is_ascii_hexdigit());
    if !valid {
        return Err(AppError::Validation(
            "color must be a hex colour like #1f6feb".to_string(),
        ));
    }
    Ok(value.to_ascii_lowercase())
}

/// Validate one page dimension (`rows` or `cols`).
pub(crate) fn validate_dim(value: i32, field: &str) -> Result<i32, AppError> {
    if !(MIN_BINDER_DIM..=MAX_BINDER_DIM).contains(&value) {
        return Err(AppError::Validation(format!(
            "{field} must be between {MIN_BINDER_DIM} and {MAX_BINDER_DIM}"
        )));
    }
    Ok(value)
}

/// Validate a slot index's **shape** — a page slot `0..MAX_BINDER_SLOTS` or a position some
/// cover could have (`-MAX_BINDER_COVER_SLOTS..=-1`) — before any binder is read. The bound
/// against this binder's own cover is [`validate_slot`], on the write transaction.
pub(crate) fn validate_position(value: i32, field: &str) -> Result<i32, AppError> {
    if !(-MAX_BINDER_COVER_SLOTS..MAX_BINDER_SLOTS).contains(&value) {
        return Err(AppError::Validation(format!(
            "{field} must be a page slot between 0 and {} or a cover pocket between -1 and \
             -{MAX_BINDER_COVER_SLOTS}",
            MAX_BINDER_SLOTS - 1
        )));
    }
    Ok(value)
}

/// Whether `position` addresses a cover pocket (any negative position).
pub(crate) fn is_cover_position(position: i32) -> bool {
    position < 0
}

/// The 1-based cover pocket number of a cover position (`-1` → 1, `-12` → 12), for messages.
pub(crate) fn cover_pocket_number(position: i32) -> i32 {
    position.saturating_neg()
}

/// Validate a slot index against **this** binder: a page slot `0..MAX_BINDER_SLOTS`, or one of
/// its `cover_slots` cover pockets (`-cover_slots..=-1`). Callers pass the `cover_slots` of the
/// binder row read through the write transaction (after `begin_binder_write`), so a
/// concurrent PATCH shrinking the cover can't slip between the check and the write.
pub(crate) fn validate_slot(position: i32, cover_slots: i32, field: &str) -> Result<i32, AppError> {
    let position = validate_position(position, field)?;
    if is_cover_position(position) && cover_pocket_number(position) > cover_slots {
        return Err(AppError::Validation(match cover_slots {
            0 => format!("{field} {position} is a cover pocket, but this binder has no cover page"),
            1 => format!(
                "{field} {position} is not a cover pocket: this binder has 1 cover pocket (-1)"
            ),
            n => format!(
                "{field} {position} is not a cover pocket: this binder has {n} cover pockets \
                 (-1 to -{n})"
            ),
        }));
    }
    Ok(position)
}

/// Validate a cover-page size (`cover_slots`): `0..=MAX_BINDER_COVER_SLOTS`.
pub(crate) fn validate_cover_slots(value: i32) -> Result<i32, AppError> {
    if !(0..=MAX_BINDER_COVER_SLOTS).contains(&value) {
        return Err(AppError::Validation(format!(
            "cover_slots must be between 0 and {MAX_BINDER_COVER_SLOTS}"
        )));
    }
    Ok(value)
}

/// "Now", for a write's timestamps.
pub(crate) fn now() -> DateTimeUtc {
    Utc::now()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_six_hex_digits_normalised_lowercase() {
        assert_eq!(validate_color("#1F6FEB").ok().as_deref(), Some("#1f6feb"));
        assert_eq!(validate_color(" #abcdef ").ok().as_deref(), Some("#abcdef"));
        for bad in ["", "#abc", "1f6feb", "#1f6feg", "#1f6feb0", "red", "#ééé"] {
            assert!(validate_color(bad).is_err(), "{bad:?} accepted");
        }
    }

    #[test]
    fn dimensions_and_positions_are_bounded() {
        assert!(validate_dim(1, "rows").is_ok());
        assert!(validate_dim(6, "rows").is_ok());
        assert!(validate_dim(0, "rows").is_err());
        assert!(validate_dim(7, "cols").is_err());
        assert!(validate_position(0, "position").is_ok());
        assert!(validate_position(MAX_BINDER_SLOTS - 1, "position").is_ok());
        assert!(validate_position(MAX_BINDER_SLOTS, "position").is_err());
        assert!(validate_position(-1, "position").is_ok());
        assert!(validate_position(-MAX_BINDER_COVER_SLOTS, "position").is_ok());
        assert!(validate_position(-MAX_BINDER_COVER_SLOTS - 1, "position").is_err());
        assert!(validate_position(i32::MIN, "position").is_err());
    }

    #[test]
    fn cover_pockets_are_negative_positions_bounded_by_the_binders_cover() {
        assert!(is_cover_position(-1));
        assert!(!is_cover_position(0));
        assert_eq!(cover_pocket_number(-1), 1);
        assert_eq!(cover_pocket_number(-12), 12);

        // Page slots never depend on the cover.
        assert_eq!(validate_slot(0, 0, "position").ok(), Some(0));
        assert_eq!(
            validate_slot(MAX_BINDER_SLOTS - 1, 0, "position").ok(),
            Some(MAX_BINDER_SLOTS - 1)
        );
        assert!(validate_slot(MAX_BINDER_SLOTS, 12, "position").is_err());
        // No cover: every negative position is refused.
        assert!(validate_slot(-1, 0, "position").is_err());
        // A cover of 2: -1 and -2 only.
        assert_eq!(validate_slot(-1, 2, "position").ok(), Some(-1));
        assert_eq!(validate_slot(-2, 2, "position").ok(), Some(-2));
        assert!(validate_slot(-3, 2, "position").is_err());
        // The largest cover reaches -12 and no further.
        assert!(validate_slot(-12, 12, "position").is_ok());
        assert!(validate_slot(-13, 12, "position").is_err());
        // The message names the binder's cover.
        let Err(AppError::Validation(message)) = validate_slot(-3, 2, "to") else {
            panic!("expected a validation error");
        };
        assert!(message.contains("2 cover pockets"), "{message}");
    }

    #[test]
    fn cover_sizes_are_zero_to_twelve() {
        assert_eq!(validate_cover_slots(0).ok(), Some(0));
        assert_eq!(validate_cover_slots(12).ok(), Some(12));
        assert!(validate_cover_slots(13).is_err());
        assert!(validate_cover_slots(-1).is_err());
    }
}
