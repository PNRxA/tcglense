//! Per-set **stats**: `GET /api/games/{game}/sets/{code}/stats` — what a set is made of. Its
//! colour, rarity, mana-curve and card-type mix, its top keywords and artists, how much of it
//! is new, and what one of each printing costs (and how much of that sits in its five dearest
//! printings).
//!
//! **One definition of a set's printings and of their value.** The rows are
//! [`set_grid_query`](crate::handlers::collection::set_grid_query)'s — the set's grid rows, so a
//! folded foil-★ is never a printing of its own — and the cost is one copy of each at
//! [`cheapest_single_cents`](crate::handlers::shared::valuation::cheapest_single_cents),
//! unpriced counted, never $0: exactly the collection's "missing from this set" for a
//! collection that holds none of it.
//!
//! **One narrow query, then a pure fold** ([`load`] → [`fold`]): a single set's grid rows, the
//! columns the fold reads, no per-row subplan. Gameplay stats count distinct cards (folded by
//! identity); rarity, artists and cost count printings — every field says which.
//!
//! **The same for every visitor**: public, no auth read, catalog data only (the per-user
//! owned counts on the set page are separate authed reads) — CDN + `ETag` cached in the public
//! catalog group like the set's other reads. Computed per request: one set is bounded (the
//! largest are a few thousand printings) and the CDN shields the origin, so no memo.

mod dto;
mod fold;
mod load;

use axum::Json;
use axum::extract::State;

use crate::error::AppError;
use crate::extract::Path;
use crate::handlers::shared::{load_set, require_game};
use crate::state::AppState;

pub use dto::SetStats;

/// Set stats
///
/// `GET /api/games/{game}/sets/{code}/stats` -> the set's catalog statistics: colour
/// identity, rarity, mana curve and card-type mix, the top keywords and artists, new cards vs
/// reprints, and the cost of one copy of each printing with its five dearest printings. Colour,
/// curve, type, keywords and reprints count distinct cards; rarity, artists and cost count
/// printings. A stat the set can't support (nothing with a mana value, nothing priced, no
/// reprint flags) is empty or `null`. The same for every visitor and CDN-cacheable.
#[utoipa::path(
    get,
    path = "/api/games/{game}/sets/{code}/stats",
    tag = "Cards",
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("code" = String, Path, description = "Set code, e.g. `neo`"),
    ),
    responses(
        (status = 200, description = "The set's statistics.", body = SetStats),
        (status = 404, description = "Unknown game or set."),
    ),
)]
pub async fn set_stats(
    State(state): State<AppState>,
    Path((game, code)): Path<(String, String)>,
) -> Result<Json<SetStats>, AppError> {
    require_game(&game)?;
    let set = load_set(&state, &game, &code).await?;
    let rows = load::set_rows(&state.db, &game, &set.code).await?;
    Ok(Json(fold::fold(&set.code, &rows)))
}
