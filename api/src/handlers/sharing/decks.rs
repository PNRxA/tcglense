//! Unauthenticated public **deck** reads, addressed by handle: `/api/u/{handle}/decks...`.
//!
//! Per-deck sharing (issue #363) mirrors the per-collection sharing model (#361), but the
//! shareable unit is a single deck, so the flag is an `is_public` **column on the deck row**
//! (no separate visibility table): `public_deck` just loads the deck filtered on
//! `is_public`. Identity resolution reuses `resolve_public_user` verbatim. Every miss —
//! unknown handle, private/absent deck — is the same `404` (no existence oracle). Lives in
//! the router's `public_holdings` group (CDN-cacheable, ETag'd).

use axum::{
    Json,
    extract::State,
    http::{HeaderValue, header},
    response::{IntoResponse, Response},
};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};

use crate::entities::deck;
use crate::entities::prelude::Deck;
use crate::error::AppError;
use crate::extract::{Path, Query};
use crate::handlers::decks::{
    DeckAnalytics, DeckBracketEstimate, DeckCombos, DeckDetail, DeckGroupOdds, DeckLegality,
    DeckManaBase, DeckPricing, DeckResponse, DeckRoles, DeckTokens, GoldfishHand, GoldfishParams,
    OddsParams, OddsRequest, StatsParams, analyse_bracket, analyse_combos, analyse_goldfish,
    analyse_legality, analyse_mana, analyse_odds, analyse_pricing, analyse_roles, analyse_stats,
    analyse_tokens, deck_detail, deck_headers, load_analysis, load_analysis_with_cards,
};
use crate::handlers::shared::DataBody;
use crate::state::AppState;

use super::resolve_public_user;

/// A single 404 for every "no public deck here" case — unknown handle/user, or a
/// private/absent deck — so the surface never confirms a deck id or handle exists.
fn not_here() -> AppError {
    AppError::NotFound("deck not found".to_string())
}

/// Resolve a public handle, collapsing its "unknown handle" 404 into the same
/// [`not_here`] body a private/absent deck returns — so an unknown handle and a real
/// handle-with-nothing-public are indistinguishable (no username-enumeration oracle).
/// A genuine (non-404) error is preserved.
async fn resolve_or_not_here(
    state: &AppState,
    handle: &str,
) -> Result<crate::entities::user::Model, AppError> {
    resolve_public_user(state, handle)
        .await
        .map_err(|e| match e {
            AppError::NotFound(_) => not_here(),
            other => other,
        })
}

/// Resolve a public deck by its owner's handle + id, or a uniform [`not_here`] 404. Shared by
/// the public read ([`public_deck`]) and the authenticated copy
/// ([`copy_public_deck`](crate::handlers::decks::copy_public_deck)) so both collapse "unknown
/// handle" and "private/absent deck" into the identical 404 body — no existence oracle over
/// handles or deck ids. Returns the owner (for `handle_of`) alongside the deck.
pub(crate) async fn load_public_deck(
    state: &AppState,
    handle: &str,
    deck_id: i32,
) -> Result<(crate::entities::user::Model, deck::Model), AppError> {
    let user = resolve_or_not_here(state, handle).await?;
    let deck = Deck::find_by_id(deck_id)
        .filter(deck::Column::UserId.eq(user.id))
        .filter(deck::Column::IsPublic.eq(true))
        .one(&state.db)
        .await?
        .ok_or_else(not_here)?;
    Ok((user, deck))
}

/// Whether the user has at least one publicly-shared deck. Lets the public profile
/// (`public_profile`) still resolve for someone who has shared **only** decks and no
/// collection — without inventing a new oracle (their decks are already listable at
/// `/api/u/{handle}/decks`).
pub(super) async fn user_has_public_deck(
    db: &sea_orm::DatabaseConnection,
    user_id: i32,
) -> Result<bool, AppError> {
    Ok(Deck::find()
        .filter(deck::Column::UserId.eq(user_id))
        .filter(deck::Column::IsPublic.eq(true))
        .one(db)
        .await?
        .is_some())
}

/// List public decks
///
/// `GET /api/u/{handle}/decks` -> the owner's public decks (across games), newest first,
/// each with its card count, colour identity, and commander(s).
/// `404` when the handle is unknown **or** the user has no public deck — the same
/// non-oracle stance as the public profile (a valid handle with nothing public is
/// indistinguishable from an unknown one).
#[utoipa::path(
    get,
    path = "/api/u/{handle}/decks",
    tag = "Public sharing",
    params(
        ("handle" = String, Path, description = "The owner's public handle, e.g. `alice-0001`"),
    ),
    responses(
        (status = 200, description = "The owner's public decks across games, newest first.", body = DataBody<Vec<DeckResponse>>),
        (status = 404, description = "Unknown handle, or the user has no public deck."),
    ),
)]
pub async fn public_decks(
    State(state): State<AppState>,
    Path(handle): Path<String>,
) -> Result<Json<DataBody<Vec<DeckResponse>>>, AppError> {
    let data = public_decks_for(&state, &handle).await?;
    Ok(Json(DataBody { data }))
}

/// `handle`'s public decks across games, newest first, or the one [`not_here`] `404` for
/// an unknown handle and for a user with no public deck: the core behind [`public_decks`],
/// shared with the MCP `list_decks` (`handle`) and `get_public_profile` tools.
pub(crate) async fn public_decks_for(
    state: &AppState,
    handle: &str,
) -> Result<Vec<DeckResponse>, AppError> {
    let user = resolve_or_not_here(state, handle).await?;
    let decks = Deck::find()
        .filter(deck::Column::UserId.eq(user.id))
        .filter(deck::Column::IsPublic.eq(true))
        .order_by_desc(deck::Column::UpdatedAt)
        .order_by_desc(deck::Column::Id)
        .all(&state.db)
        .await?;
    if decks.is_empty() {
        return Err(not_here());
    }

    deck_headers(&state.db, &decks).await
}

/// Get public deck
///
/// `GET /api/u/{handle}/decks/{deck_id}` -> a public deck's full detail (the shareable
/// view). `404` when the handle is unknown or the deck is private/absent. Carries the owner
/// handle (so the SPA can link the author) but no other PII.
#[utoipa::path(
    get,
    path = "/api/u/{handle}/decks/{deck_id}",
    tag = "Public sharing",
    params(
        ("handle" = String, Path, description = "The owner's public handle, e.g. `alice-0001`"),
        ("deck_id" = i32, Path, description = "The deck's id"),
    ),
    responses(
        (status = 200, description = "The public deck's full detail (the shareable view).", body = DeckDetail),
        (status = 404, description = "Unknown handle, or the deck is private/absent."),
    ),
)]
pub async fn public_deck(
    State(state): State<AppState>,
    Path((handle, deck_id)): Path<(String, i32)>,
) -> Result<Json<DeckDetail>, AppError> {
    let (user, deck) = load_public_deck(&state, &handle, deck_id).await?;
    let handle = crate::auth::username::handle_of(&user);
    Ok(Json(deck_detail(&state, &deck, handle).await?))
}

// ---------- Analysis mirrors (issue #596) ----------
//
// The deck-analysis reads, for a deck whose owner shared it. Each resolves the deck
// through the same `load_public_deck` gate as `public_deck` — so an unknown handle and a
// private deck stay the one indistinguishable 404 — and then calls the identical
// `analyse_*` entry point the owner's own read uses. There is deliberately no second
// implementation here: a public deck and its owner's copy must never disagree about the
// deck's composition, its legality, its bracket, or the hand a seed deals.

/// Public deck analytics
///
/// `GET /api/u/{handle}/decks/{deck_id}/stats` -> the composition and draw odds of a public
/// deck, identical to what its owner sees. `404` when the handle is unknown or the deck is
/// private/absent.
#[utoipa::path(
    get,
    path = "/api/u/{handle}/decks/{deck_id}/stats",
    tag = "Public sharing",
    params(
        ("handle" = String, Path, description = "The owner's public handle, e.g. `alice-0001`"),
        ("deck_id" = i32, Path, description = "The deck's id"),
        StatsParams,
    ),
    responses(
        (status = 200, description = "Composition of the deck and of its library, plus draw odds.", body = DeckAnalytics),
        (status = 404, description = "Unknown handle, or the deck is private/absent."),
        (status = 422, description = "A section id in `sections` is not a number."),
    ),
)]
pub async fn public_deck_stats(
    State(state): State<AppState>,
    Path((handle, deck_id)): Path<(String, i32)>,
    Query(params): Query<StatsParams>,
) -> Result<Json<DeckAnalytics>, AppError> {
    let (_, deck) = load_public_deck(&state, &handle, deck_id).await?;
    Ok(Json(public_deck_stats_for(&state, &deck, &params).await?))
}

/// The core behind [`public_deck_stats`], for a deck [`load_public_deck`] already resolved.
pub(crate) async fn public_deck_stats_for(
    state: &AppState,
    deck: &deck::Model,
    params: &StatsParams,
) -> Result<DeckAnalytics, AppError> {
    let input = load_analysis(state, deck.id).await?;
    analyse_stats(&input, params)
}

/// Public deck group draw odds
///
/// `GET /api/u/{handle}/decks/{deck_id}/odds` -> the group draw odds of a public deck (up to 4
/// conditions combined with AND), identical to what its owner sees. A role group is a floor.
/// `404` when the handle is unknown or the deck is private/absent.
#[utoipa::path(
    get,
    path = "/api/u/{handle}/decks/{deck_id}/odds",
    tag = "Public sharing",
    params(
        ("handle" = String, Path, description = "The owner's public handle, e.g. `alice-0001`"),
        ("deck_id" = i32, Path, description = "The deck's id"),
        OddsParams,
    ),
    responses(
        (status = 200, description = "The joint probability, its curve, and each condition's group and odds.", body = DeckGroupOdds),
        (status = 404, description = "Unknown handle, or the deck is private/absent."),
        (status = 422, description = "A condition is malformed or out of bounds, `cards_seen` is outside 1–30, a section id is not a number, or a section group names no section of the deck."),
    ),
)]
pub async fn public_deck_odds(
    State(state): State<AppState>,
    Path((handle, deck_id)): Path<(String, i32)>,
    Query(params): Query<OddsParams>,
) -> Result<Json<DeckGroupOdds>, AppError> {
    let request = params.parse()?;
    let (_, deck) = load_public_deck(&state, &handle, deck_id).await?;
    Ok(Json(public_deck_odds_for(&state, &deck, &request).await?))
}

/// The core behind [`public_deck_odds`], for a deck [`load_public_deck`] already resolved.
pub(crate) async fn public_deck_odds_for(
    state: &AppState,
    deck: &deck::Model,
    request: &OddsRequest,
) -> Result<DeckGroupOdds, AppError> {
    let input = load_analysis(state, deck.id).await?;
    analyse_odds(&input, request)
}

/// Public deck legality
///
/// `GET /api/u/{handle}/decks/{deck_id}/legality` -> a public deck's legality verdict
/// against its own format. `data` is null when that format isn't one legality is tracked
/// for. `404` when the handle is unknown or the deck is private/absent.
#[utoipa::path(
    get,
    path = "/api/u/{handle}/decks/{deck_id}/legality",
    tag = "Public sharing",
    params(
        ("handle" = String, Path, description = "The owner's public handle, e.g. `alice-0001`"),
        ("deck_id" = i32, Path, description = "The deck's id"),
    ),
    responses(
        (status = 200, description = "The deck's legality verdict, or null when its format isn't tracked.", body = DataBody<Option<DeckLegality>>),
        (status = 404, description = "Unknown handle, or the deck is private/absent."),
    ),
)]
pub async fn public_deck_legality(
    State(state): State<AppState>,
    Path((handle, deck_id)): Path<(String, i32)>,
) -> Result<Json<DataBody<Option<DeckLegality>>>, AppError> {
    let (_, deck) = load_public_deck(&state, &handle, deck_id).await?;
    Ok(Json(DataBody {
        data: public_deck_legality_for(&state, &deck).await?,
    }))
}

/// The core behind [`public_deck_legality`], for a deck [`load_public_deck`] already
/// resolved: `None` when its format isn't one legality is tracked for.
pub(crate) async fn public_deck_legality_for(
    state: &AppState,
    deck: &deck::Model,
) -> Result<Option<DeckLegality>, AppError> {
    let input = load_analysis(state, deck.id).await?;
    Ok(analyse_legality(deck.format.as_deref(), &input))
}

/// Public deck bracket
///
/// `GET /api/u/{handle}/decks/{deck_id}/bracket` -> a public deck's estimated Commander
/// bracket, identical to what its owner sees. `data` is null unless the deck's format is
/// Commander. `404` when the handle is unknown or the deck is private/absent.
#[utoipa::path(
    get,
    path = "/api/u/{handle}/decks/{deck_id}/bracket",
    tag = "Public sharing",
    params(
        ("handle" = String, Path, description = "The owner's public handle, e.g. `alice-0001`"),
        ("deck_id" = i32, Path, description = "The deck's id"),
    ),
    responses(
        (status = 200, description = "The estimated bracket, or null when the deck isn't a Commander deck.", body = DataBody<Option<DeckBracketEstimate>>),
        (status = 404, description = "Unknown handle, or the deck is private/absent."),
    ),
)]
pub async fn public_deck_bracket(
    State(state): State<AppState>,
    Path((handle, deck_id)): Path<(String, i32)>,
) -> Result<Json<DataBody<Option<DeckBracketEstimate>>>, AppError> {
    let (_, deck) = load_public_deck(&state, &handle, deck_id).await?;
    Ok(Json(DataBody {
        data: public_deck_bracket_for(&state, &deck).await?,
    }))
}

/// The core behind [`public_deck_bracket`], for a deck [`load_public_deck`] already
/// resolved: `None` unless its format is Commander.
pub(crate) async fn public_deck_bracket_for(
    state: &AppState,
    deck: &deck::Model,
) -> Result<Option<DeckBracketEstimate>, AppError> {
    let input = load_analysis(state, deck.id).await?;
    Ok(analyse_bracket(deck.format.as_deref(), &input))
}

/// Public deck card roles
///
/// `GET /api/u/{handle}/decks/{deck_id}/roles` -> a public deck's role counts (ramp, draw,
/// removal, wipes, counters, tutors, recursion, protection), identical to what its owner
/// sees. `404` when the handle is unknown or the deck is private/absent.
#[utoipa::path(
    get,
    path = "/api/u/{handle}/decks/{deck_id}/roles",
    tag = "Public sharing",
    params(
        ("handle" = String, Path, description = "The owner's public handle, e.g. `alice-0001`"),
        ("deck_id" = i32, Path, description = "The deck's id"),
    ),
    responses(
        (status = 200, description = "The deck's role counts, the cards behind each, and which roles each printing fills.", body = DeckRoles),
        (status = 404, description = "Unknown handle, or the deck is private/absent."),
    ),
)]
pub async fn public_deck_roles(
    State(state): State<AppState>,
    Path((handle, deck_id)): Path<(String, i32)>,
) -> Result<Json<DeckRoles>, AppError> {
    let (_, deck) = load_public_deck(&state, &handle, deck_id).await?;
    Ok(Json(public_deck_roles_for(&state, &deck).await?))
}

/// The core behind [`public_deck_roles`], for a deck [`load_public_deck`] already resolved.
pub(crate) async fn public_deck_roles_for(
    state: &AppState,
    deck: &deck::Model,
) -> Result<DeckRoles, AppError> {
    let input = load_analysis(state, deck.id).await?;
    Ok(analyse_roles(&input))
}

/// Tokens a public deck makes
///
/// `GET /api/u/{handle}/decks/{deck_id}/tokens` -> the tokens and emblems a public deck's
/// cards make, identical to what its owner sees. `404` when the handle is unknown or the
/// deck is private/absent.
#[utoipa::path(
    get,
    path = "/api/u/{handle}/decks/{deck_id}/tokens",
    tag = "Public sharing",
    params(
        ("handle" = String, Path, description = "The owner's public handle, e.g. `alice-0001`"),
        ("deck_id" = i32, Path, description = "The deck's id"),
    ),
    responses(
        (status = 200, description = "The tokens the deck makes, most-made first.", body = DeckTokens),
        (status = 404, description = "Unknown handle, or the deck is private/absent."),
    ),
)]
pub async fn public_deck_tokens(
    State(state): State<AppState>,
    Path((handle, deck_id)): Path<(String, i32)>,
) -> Result<Json<DeckTokens>, AppError> {
    let (_, deck) = load_public_deck(&state, &handle, deck_id).await?;
    Ok(Json(public_deck_tokens_for(&state, &deck).await?))
}

/// The core behind [`public_deck_tokens`], for a deck [`load_public_deck`] already resolved.
pub(crate) async fn public_deck_tokens_for(
    state: &AppState,
    deck: &deck::Model,
) -> Result<DeckTokens, AppError> {
    let input = load_analysis(state, deck.id).await?;
    // The deck row's own game, not a path segment — this surface addresses a deck by handle
    // and id alone.
    analyse_tokens(state, &deck.game, &input).await
}

/// Public deck mana base
///
/// `GET /api/u/{handle}/decks/{deck_id}/mana` -> a public deck's colour requirements against
/// its sources, identical to what its owner sees. `404` when the handle is unknown or the
/// deck is private/absent.
#[utoipa::path(
    get,
    path = "/api/u/{handle}/decks/{deck_id}/mana",
    tag = "Public sharing",
    params(
        ("handle" = String, Path, description = "The owner's public handle, e.g. `alice-0001`"),
        ("deck_id" = i32, Path, description = "The deck's id"),
    ),
    responses(
        (status = 200, description = "Per-colour pips, sources, Karsten's threshold and the verdict.", body = DeckManaBase),
        (status = 404, description = "Unknown handle, or the deck is private/absent."),
    ),
)]
pub async fn public_deck_mana(
    State(state): State<AppState>,
    Path((handle, deck_id)): Path<(String, i32)>,
) -> Result<Json<DeckManaBase>, AppError> {
    let (_, deck) = load_public_deck(&state, &handle, deck_id).await?;
    Ok(Json(public_deck_mana_for(&state, &deck).await?))
}

/// The core behind [`public_deck_mana`], for a deck [`load_public_deck`] already resolved.
pub(crate) async fn public_deck_mana_for(
    state: &AppState,
    deck: &deck::Model,
) -> Result<DeckManaBase, AppError> {
    let input = load_analysis(state, deck.id).await?;
    Ok(analyse_mana(deck.format.as_deref(), &input))
}

/// Combos in a public deck
///
/// `GET /api/u/{handle}/decks/{deck_id}/combos` -> the Commander Spellbook combos a public
/// deck can assemble and the ones it is one card short of, through the same core as the
/// owner's read (issue #683). `404` when the handle is unknown or the deck is
/// private/absent.
#[utoipa::path(
    get,
    path = "/api/u/{handle}/decks/{deck_id}/combos",
    tag = "Public sharing",
    params(
        ("handle" = String, Path, description = "The owner's public handle, e.g. `alice-0001`"),
        ("deck_id" = i32, Path, description = "The deck's id"),
    ),
    responses(
        (status = 200, description = "The combos the deck can assemble, and the ones it is one card short of.", body = DeckCombos),
        (status = 404, description = "Unknown handle, or the deck is private/absent."),
    ),
)]
pub async fn public_deck_combos(
    State(state): State<AppState>,
    Path((handle, deck_id)): Path<(String, i32)>,
) -> Result<Json<DeckCombos>, AppError> {
    let (_, deck) = load_public_deck(&state, &handle, deck_id).await?;
    Ok(Json(public_deck_combos_for(&state, &deck).await?))
}

/// The core behind [`public_deck_combos`], for a deck [`load_public_deck`] already resolved.
pub(crate) async fn public_deck_combos_for(
    state: &AppState,
    deck: &deck::Model,
) -> Result<DeckCombos, AppError> {
    let input = load_analysis(state, deck.id).await?;
    analyse_combos(state, &deck.game, deck.format.as_deref(), &input).await
}

/// Public deck pricing breakdown
///
/// `GET /api/u/{handle}/decks/{deck_id}/pricing` -> where a public deck's value is — every
/// row priced as held with its cheapest printing and saving, plus the totals — identical to
/// what its owner sees (issue #672). `404` when the handle is unknown or the deck is
/// private/absent.
#[utoipa::path(
    get,
    path = "/api/u/{handle}/decks/{deck_id}/pricing",
    tag = "Public sharing",
    params(
        ("handle" = String, Path, description = "The owner's public handle, e.g. `alice-0001`"),
        ("deck_id" = i32, Path, description = "The deck's id"),
    ),
    responses(
        (status = 200, description = "The deck's rows priced as held, most expensive first, each with its cheapest printing and saving, plus the totals.", body = DeckPricing),
        (status = 404, description = "Unknown handle, or the deck is private/absent."),
    ),
)]
pub async fn public_deck_pricing(
    State(state): State<AppState>,
    Path((handle, deck_id)): Path<(String, i32)>,
) -> Result<Json<DeckPricing>, AppError> {
    let (_, deck) = load_public_deck(&state, &handle, deck_id).await?;
    Ok(Json(public_deck_pricing_for(&state, &deck).await?))
}

/// The core behind [`public_deck_pricing`], for a deck [`load_public_deck`] already resolved.
pub(crate) async fn public_deck_pricing_for(
    state: &AppState,
    deck: &deck::Model,
) -> Result<DeckPricing, AppError> {
    let (input, models) = load_analysis_with_cards(state, deck.id).await?;
    // The deck row's own game, as the token mirror reads it — this surface addresses a deck
    // by handle and id alone.
    analyse_pricing(state, &deck.game, &input, &models).await
}

/// Goldfish a public deck
///
/// `GET /api/u/{handle}/decks/{deck_id}/goldfish` -> deal a sample hand from a public deck,
/// with the same seeded, stateless engine the owner's own read uses — so a hand can be
/// shared as a URL by anyone who can see the deck. `404` when the handle is unknown or the
/// deck is private/absent.
#[utoipa::path(
    get,
    path = "/api/u/{handle}/decks/{deck_id}/goldfish",
    tag = "Public sharing",
    params(
        ("handle" = String, Path, description = "The owner's public handle, e.g. `alice-0001`"),
        ("deck_id" = i32, Path, description = "The deck's id"),
        GoldfishParams,
    ),
    responses(
        (status = 200, description = "The dealt hand, what was bottomed, and what's left in the library. `Cache-Control: no-store` when `seed` was omitted (the hand is then not a function of the URL); otherwise shared-cacheable like the other public reads.", body = GoldfishHand),
        (status = 404, description = "Unknown handle, or the deck is private/absent."),
        (status = 422, description = "A parameter is out of range, the library is too large to shuffle, or a bottomed card isn't in the hand."),
    ),
)]
pub async fn public_deck_goldfish(
    State(state): State<AppState>,
    Path((handle, deck_id)): Path<(String, i32)>,
    Query(params): Query<GoldfishParams>,
) -> Result<Response, AppError> {
    let (_, deck) = load_public_deck(&state, &handle, deck_id).await?;
    // This route sits in the CDN-cacheable `public_holdings` group, which is right for every
    // *seeded* request: the hand is a pure function of the URL, so caching it caches the
    // answer. Without `?seed=` the server mints a random one, and the first response would
    // then be pinned as "the" hand for every visitor for the CDN's whole TTL. The cache
    // layer defers to a header set here, so opt that one case out.
    let volatile = params.seed.is_none();
    let hand = public_deck_goldfish_for(&state, &deck, &params).await?;
    let mut response = Json(hand).into_response();
    if volatile {
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    Ok(response)
}

/// The core behind [`public_deck_goldfish`], for a deck [`load_public_deck`] already
/// resolved: a hand dealt for `params` (a `None` seed draws a fresh random one, echoed back
/// in the hand). `422` for an out-of-range parameter, an oversized library or a bottomed card
/// not in the hand.
pub(crate) async fn public_deck_goldfish_for(
    state: &AppState,
    deck: &deck::Model,
    params: &GoldfishParams,
) -> Result<GoldfishHand, AppError> {
    let (input, models) = load_analysis_with_cards(state, deck.id).await?;
    analyse_goldfish(&input, &models, params)
}
