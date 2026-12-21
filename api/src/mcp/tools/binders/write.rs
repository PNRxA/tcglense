//! The binder gap writes: `fill_binder_gaps` (the REST fill, `POST …/reservations/fill`,
//! through [`fill_reservations_on`]) and `add_binder_gaps_to_wish_list` (`POST
//! …/reservations/wishlist`, through [`add_gaps_to_wishlist`] / [`add_gaps_to_wishlist_in`]).
//!
//! Both are write tools (`server.rs`' dispatch refuses them for a read-only credential before
//! `run` is reached) and both REST routes are the per-user `Import` class, which `/api/mcp`
//! (one General path) charges in-tool ([`rate::BINDER_FILL`], [`rate::BINDER_WISHLIST`]) after
//! the argument checks and before any DB work.
//!
//! With `preview: true` ([`super::super::preview`]) the same cores run on one transaction that
//! is then rolled back: the fill's `begin_binder_write` opens a savepoint under it, and the
//! answer's detail is read through it; the wish-list add runs its `_in` form there (no commit,
//! so no `bump_surface_holdings`). A preview charges the same class: it does the same work.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use sea_orm::{ConnectionTrait, TransactionTrait};
use serde::{Deserialize, Serialize};

use crate::handlers::binders::gaps::wishlist::{add_gaps_to_wishlist, add_gaps_to_wishlist_in};
use crate::handlers::binders::{
    BinderGapsToWishlistResponse, BinderViewer, binder_detail, fill_reservations_on, load_binder,
};

use super::super::super::dto::CardLine;
use super::super::{ToolContext, ToolFailure, input_schema, preview, rate, resolve_game, write};
use super::{BinderRef, FILL_CONFIRMATION, WISHLIST_CONFIRMATION, at, resolve_binder_id};

pub const FILL_NAME: &str = "fill_binder_gaps";
pub const WISHLIST_NAME: &str = "add_binder_gaps_to_wish_list";
/// Most placements one answer lists; `filled` is exact.
pub const MAX_PLACED: usize = 200;

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct BinderGapsInput {
    /// From list_binders.
    #[schemars(range(min = 1))]
    pub binder_id: i64,
    /// Default "mtg", the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
    /// Dry run: writes nothing, answers what the real call would, marked `preview: true`.
    #[serde(default)]
    #[schemars(with = "bool")]
    pub preview: Option<bool>,
}

/// One gap the fill placed a copy into.
#[derive(Debug, Serialize)]
pub struct Placed {
    pub at: String,
    pub position: i32,
    #[serde(flatten)]
    pub card: CardLine,
    pub foil: bool,
}

#[derive(Debug, Serialize)]
pub struct FillBinderGapsOutput {
    pub binder: BinderRef,
    /// Gaps filled.
    pub filled: i64,
    /// Gaps still reserved.
    pub remaining: i64,
    /// What went where, in reading order (up to 200).
    pub placed: Vec<Placed>,
    /// Present (true) only on a preview: nothing was written.
    #[serde(skip_serializing_if = "preview::is_false")]
    pub preview: bool,
}

#[derive(Debug, Serialize)]
pub struct AddBinderGapsToWishListOutput {
    pub binder: BinderRef,
    #[serde(flatten)]
    pub counts: BinderGapsToWishlistResponse,
    /// Present (true) only on a preview: nothing was written.
    #[serde(skip_serializing_if = "preview::is_false")]
    pub preview: bool,
}

pub fn fill_tool() -> Tool {
    Tool::new(
        FILL_NAME,
        format!(
            "Fill a linked binder's gaps (reserved empty pockets) with the collection's free \
             copies (owned, in none of the user's linked binders — get_binder's `fill_copy`); \
             the rest stay reserved. Adds nothing to the collection; a standalone binder can't \
             be filled. {} {FILL_CONFIRMATION}",
            rate::BINDER_FILL.sentence()
        ),
        input_schema::<BinderGapsInput>(),
    )
    .with_title("Fill binder gaps")
    .with_annotations(write("Fill binder gaps", false))
}

pub fn wishlist_tool() -> Tool {
    Tool::new(
        WISHLIST_NAME,
        format!(
            "Raise the user's wish list to want a binder's gaps to buy (get_buy_list with \
             source \"binder\" lists them): per printing, at least its gap count (wanted foil \
             copies count too), the shortfall added as regular copies — a second call adds \
             nothing. `already_wanted`: gaps already covered; `skipped_fillable`: gaps \
             fill_binder_gaps can fill instead. The binder is unchanged. {} \
             {WISHLIST_CONFIRMATION}",
            rate::BINDER_WISHLIST.sentence()
        ),
        input_schema::<BinderGapsInput>(),
    )
    .with_title("Add binder gaps to wish list")
    .with_annotations(write("Add binder gaps to wish list", false))
}

pub async fn fill(
    ctx: &ToolContext<'_>,
    input: BinderGapsInput,
) -> Result<FillBinderGapsOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let binder_id = resolve_binder_id(input.binder_id)?;
    let is_preview = preview::requested(input.preview);
    // The REST route's Import class, after the shape checks and before any DB work.
    rate::BINDER_FILL.charge(ctx, FILL_NAME).await?;
    if !is_preview {
        return fill_on(ctx, &ctx.state.db, &game, binder_id, false).await;
    }
    let txn = preview::begin(ctx.state).await?;
    let outcome = fill_on(ctx, &txn, &game, binder_id, true).await;
    preview::discard(txn).await?;
    outcome
}

/// The fill and its answer on `db` — the pool for a real call, the preview's transaction
/// (every read through it) for a dry run.
async fn fill_on<C: ConnectionTrait + TransactionTrait>(
    ctx: &ToolContext<'_>,
    db: &C,
    game: &str,
    binder_id: i32,
    is_preview: bool,
) -> Result<FillBinderGapsOutput, ToolFailure> {
    let (binder, positions) =
        fill_reservations_on(db, ctx.principal.user.id, game, binder_id).await?;
    let detail = binder_detail(db, &binder, None, BinderViewer::Owner).await?;
    let mut placed: Vec<Placed> = Vec::with_capacity(positions.len().min(MAX_PLACED));
    for position in positions.iter().take(MAX_PLACED) {
        let Some(slot) = detail.slots.iter().find(|slot| slot.position == *position) else {
            continue;
        };
        let Some(card) = slot.card.clone() else {
            continue;
        };
        placed.push(Placed {
            at: at(*position, binder.rows, binder.cols),
            position: *position,
            card: CardLine::from(card),
            foil: slot.foil,
        });
    }
    Ok(FillBinderGapsOutput {
        binder: BinderRef::of(ctx.links, &binder),
        filled: i64::try_from(positions.len()).unwrap_or(i64::MAX),
        remaining: detail.summary.reserved_count.unwrap_or(0),
        placed,
        preview: is_preview,
    })
}

pub async fn add_to_wish_list(
    ctx: &ToolContext<'_>,
    input: BinderGapsInput,
) -> Result<AddBinderGapsToWishListOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let binder_id = resolve_binder_id(input.binder_id)?;
    let is_preview = preview::requested(input.preview);
    let user_id = ctx.principal.user.id;
    // The REST route's Import class, after the shape checks and before any DB work.
    rate::BINDER_WISHLIST.charge(ctx, WISHLIST_NAME).await?;
    if !is_preview {
        // Read before the write: a foreign binder is "binder not found", nothing written.
        let binder = load_binder(&ctx.state.db, user_id, &game, binder_id).await?;
        let counts = add_gaps_to_wishlist(ctx.state, user_id, &game, binder_id).await?;
        return Ok(AddBinderGapsToWishListOutput {
            binder: BinderRef::of(ctx.links, &binder),
            counts,
            preview: false,
        });
    }
    let txn = preview::begin(ctx.state).await?;
    let outcome = async {
        let binder = load_binder(&txn, user_id, &game, binder_id).await?;
        let counts = add_gaps_to_wishlist_in(&txn, user_id, &game, binder_id).await?;
        Ok::<_, ToolFailure>(AddBinderGapsToWishListOutput {
            binder: BinderRef::of(ctx.links, &binder),
            counts,
            preview: true,
        })
    }
    .await;
    preview::discard(txn).await?;
    outcome
}
