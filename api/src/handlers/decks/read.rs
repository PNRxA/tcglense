//! Deck read endpoints: the deck list (headers + card counts) and the full single-deck
//! view (metadata + sections + every card + a value summary).

use axum::{Json, extract::State};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};

use crate::auth::extractor::AuthUser;
use crate::entities::prelude::{Card, Deck, DeckCard, DeckSection};
use crate::entities::{card, deck, deck_card, deck_section};
use crate::error::AppError;
use crate::extract::Path;
use crate::handlers::shared::valuation::resolve_bulk_threshold_cents;
use crate::handlers::shared::{
    CardResponse, DataBody, every_word_matches, require_game, summarize_holdings,
};
use crate::state::AppState;

use super::{
    DeckCardEntry, DeckDetail, DeckResponse, DeckSectionResponse, deck_headers, load_deck,
};

/// List decks
///
/// `GET /api/decks/{game}` -> the signed-in user's decks for a game, most-recently-updated
/// first, each with its total card count, colour identity, and commander(s). Not paginated
/// (a user has few decks); returns `{ data: Deck[] }`.
#[utoipa::path(
    get,
    path = "/api/decks/{game}",
    tag = "Decks",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
    ),
    responses(
        (status = 200, description = "The caller's decks for the game, newest-updated first.", body = DataBody<Vec<DeckResponse>>),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Unknown game."),
    ),
)]
pub async fn list_decks(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(game): Path<String>,
) -> Result<Json<DataBody<Vec<DeckResponse>>>, AppError> {
    require_game(&game)?;
    let data = user_decks(&state, user.id, &game, None).await?;
    Ok(Json(DataBody { data }))
}

/// Every deck `user_id` has for `game`, most-recently-updated first (id breaking the tie),
/// each dressed as a list header through [`deck_headers`].
///
/// The core behind [`list_decks`], shared with the MCP `list_decks` tool so an assistant
/// reads the deck list in exactly the order and shape the deck page does. The caller has
/// already validated `game`.
///
/// `name` (MCP only; the REST list passes `None`) keeps just the decks whose name holds
/// every whitespace-separated word of it, case-insensitively — the shared
/// [`every_word_matches`] rule the precon and sealed-product searches use — applied in the
/// query, before any header is built. It scans only this user's decks for the game (at most
/// the per-game deck cap), so it needs no index of its own.
pub(crate) async fn user_decks(
    state: &AppState,
    user_id: i32,
    game: &str,
    name: Option<&str>,
) -> Result<Vec<DeckResponse>, AppError> {
    let mut query = Deck::find()
        .filter(deck::Column::UserId.eq(user_id))
        .filter(deck::Column::Game.eq(game));
    if let Some(name) = name {
        query = query.filter(every_word_matches(
            (deck::Entity, deck::Column::Name),
            name,
        )?);
    }
    let decks = query
        .order_by_desc(deck::Column::UpdatedAt)
        .order_by_desc(deck::Column::Id)
        .all(&state.db)
        .await?;
    deck_headers(&state.db, &decks).await
}

/// Get deck
///
/// `GET /api/decks/{game}/{deck_id}` -> the full deck: metadata, sections in order, every
/// card, and the value/copy summary. `404` if the deck isn't the caller's.
#[utoipa::path(
    get,
    path = "/api/decks/{game}/{deck_id}",
    tag = "Decks",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("deck_id" = i32, Path, description = "Deck id"),
    ),
    responses(
        (status = 200, description = "The full deck: metadata, sections, cards, and value summary.", body = DeckDetail),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Unknown game, or the deck is not the caller's."),
    ),
)]
pub async fn get_deck(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path((game, deck_id)): Path<(String, i32)>,
) -> Result<Json<DeckDetail>, AppError> {
    require_game(&game)?;
    let deck = load_deck(&state, user.id, &game, deck_id).await?;
    let handle = crate::auth::username::handle_of(&user);
    Ok(Json(deck_detail(&state, &deck, handle).await?))
}

/// Build the full [`DeckDetail`] for a deck, parameterised by the owner's `handle` so the
/// authed reader ([`get_deck`]) and the public reader
/// ([`crate::handlers::sharing::decks::public_deck`]) share the exact query + shaping.
///
/// A deck card whose catalog row is gone (a re-import) is LEFT-joined to `None` and
/// skipped — for the card list *and* the summary fold — exactly as the collection reads do.
pub(crate) async fn deck_detail(
    state: &AppState,
    deck: &deck::Model,
    handle: Option<String>,
) -> Result<DeckDetail, AppError> {
    deck_detail_on(&state.db, deck, handle).await
}

/// [`deck_detail`] on any connection — a transaction's included, so an MCP preview
/// (`mcp::tools::preview`) reads the deck as its own uncommitted writes leave it.
pub(crate) async fn deck_detail_on<C: sea_orm::ConnectionTrait>(
    db: &C,
    deck: &deck::Model,
    handle: Option<String>,
) -> Result<DeckDetail, AppError> {
    let sections: Vec<DeckSectionResponse> = DeckSection::find()
        .filter(deck_section::Column::DeckId.eq(deck.id))
        .order_by_asc(deck_section::Column::Position)
        .order_by_asc(deck_section::Column::Id)
        .all(db)
        .await?
        .into_iter()
        .map(DeckSectionResponse::from)
        .collect();

    let rows: Vec<(deck_card::Model, Option<card::Model>)> = DeckCard::find()
        .find_also_related(Card)
        .filter(deck_card::Column::DeckId.eq(deck.id))
        .order_by_asc(card::Column::Name)
        .order_by_asc(deck_card::Column::Id)
        .all(db)
        .await?;

    Ok(shape_deck_detail(deck, handle, sections, rows))
}

/// Shape a deck's sections (in display order) and its card rows (ordered by card name, then
/// row) into the wire [`DeckDetail`] — the pure half of [`deck_detail`], shared with the
/// snapshot read (`decks::snapshots::view`), which hands it rows rebuilt from a snapshot so a
/// snapshot renders through the deck page's exact summary split and card shaping.
///
/// A row whose card is `None` (its catalog row is gone) is skipped for the card list *and*
/// the summary fold.
pub(crate) fn shape_deck_detail(
    deck: &deck::Model,
    handle: Option<String>,
    sections: Vec<DeckSectionResponse>,
    rows: Vec<(deck_card::Model, Option<card::Model>)>,
) -> DeckDetail {
    // Value/copy aggregates reuse the shared fold (the bulk slice is unused by the deck UI),
    // run twice over the same rows split on the maybeboard line (issue #570): `summary` is
    // the deck proper — what the header, the deck list's `card_count`, and every "how big /
    // how expensive is this deck" reader mean — and `maybeboard_summary` is what's merely
    // being considered. The partition holds *references* (the fold takes any `SummaryRow`,
    // and `&R` is one), so the split costs two pointer vectors rather than a second copy of
    // every card row, and `rows` stays intact for the ordered card list below.
    let maybeboard_sections: std::collections::HashSet<i32> = sections
        .iter()
        .filter(|section| section.is_maybeboard)
        .map(|section| section.id)
        .collect();
    let (maybeboard_rows, deck_rows): (Vec<_>, Vec<_>) = rows
        .iter()
        .partition(|(item, _)| maybeboard_sections.contains(&item.section_id));
    let bulk_threshold = resolve_bulk_threshold_cents(None);
    let summary = summarize_holdings(&deck_rows, bulk_threshold);
    let maybeboard_summary = summarize_holdings(&maybeboard_rows, bulk_threshold);

    let cards: Vec<DeckCardEntry> = rows
        .into_iter()
        .filter_map(|(item, card)| {
            card.map(|c| DeckCardEntry {
                card: CardResponse::from(c),
                section_id: item.section_id,
                quantity: item.quantity,
                foil_quantity: item.foil_quantity,
            })
        })
        .collect();

    DeckDetail {
        id: deck.id,
        game: deck.game.clone(),
        name: deck.name.clone(),
        description: deck.description.clone(),
        format: deck.format.clone(),
        folder_id: deck.folder_id,
        is_public: deck.is_public,
        handle,
        summary,
        maybeboard_summary,
        sections,
        cards,
        created_at: deck.created_at,
        updated_at: deck.updated_at,
    }
}
