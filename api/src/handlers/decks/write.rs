//! Deck write endpoints: create / update-metadata / delete a deck, move it between
//! folders, and toggle its public-sharing flag. All take [`WritableUser`] (a read-only
//! API key is `403`).

use axum::{Json, extract::State, http::StatusCode};
use chrono::Utc;
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, Set};

use crate::auth::extractor::WritableUser;
use crate::entities::prelude::{Deck, DeckSection};
use crate::entities::{deck, deck_section};
use crate::error::AppError;
use crate::extract::{JsonBody, Path};
use crate::handlers::shared::require_game;
use crate::state::AppState;

use super::{
    CreateDeckRequest, DEFAULT_SECTIONS, DeckResponse, DeckVisibility, MAX_DECK_DESCRIPTION,
    MAX_DECK_NAME, MAX_DECKS_PER_GAME, MAX_FORMAT, MoveDeckFolderRequest, SetDeckVisibilityRequest,
    UpdateDeckRequest, deck_header, load_deck, resolve_folder_ref, validate_name,
    validate_optional,
};
use crate::handlers::decks::deck_detail;

/// Create deck
///
/// `POST /api/decks/{game}` -> create a deck (seeded with the default sections) and return
/// its full detail. `422` for a blank/oversized name or over the per-game deck cap; `404`
/// if `folder_id` isn't one of the caller's folders.
#[utoipa::path(
    post,
    path = "/api/decks/{game}",
    tag = "Decks",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
    ),
    request_body = CreateDeckRequest,
    responses(
        (status = 200, description = "The newly created deck's full detail (seeded with default sections).", body = super::DeckDetail),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, or `folder_id` is not one of the caller's folders."),
        (status = 422, description = "Blank/oversized name, or over the per-game deck cap."),
    ),
)]
pub async fn create_deck(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path(game): Path<String>,
    JsonBody(payload): JsonBody<CreateDeckRequest>,
) -> Result<Json<super::DeckDetail>, AppError> {
    require_game(&game)?;
    let deck = create_deck_for(&state, user.id, &game, payload).await?;
    let handle = crate::auth::username::handle_of(&user);
    Ok(Json(deck_detail(&state, &deck, handle).await?))
}

/// Create a deck for `user_id` in `game` from a [`CreateDeckRequest`]: validate the name,
/// description and format, prove `folder_id` is the caller's, enforce the per-game deck
/// cap, insert the row and seed [`DEFAULT_SECTIONS`]. Returns the new deck row.
///
/// The core behind [`create_deck`], shared with the MCP `create_deck` tool so a deck an
/// assistant creates is validated, capped and seeded exactly as one made on the deck page.
/// The caller has already validated `game`.
pub(crate) async fn create_deck_for(
    state: &AppState,
    user_id: i32,
    game: &str,
    request: CreateDeckRequest,
) -> Result<deck::Model, AppError> {
    let name = validate_name(&request.name, "name", MAX_DECK_NAME)?;
    let description = validate_optional(request.description, "description", MAX_DECK_DESCRIPTION)?;
    let format = validate_optional(request.format, "format", MAX_FORMAT)?;
    let folder_id = resolve_folder_ref(state, user_id, game, request.folder_id).await?;

    let count = Deck::find()
        .filter(deck::Column::UserId.eq(user_id))
        .filter(deck::Column::Game.eq(game))
        .count(&state.db)
        .await?;
    if count >= MAX_DECKS_PER_GAME {
        return Err(AppError::Validation(format!(
            "you can have at most {MAX_DECKS_PER_GAME} decks per game"
        )));
    }

    let now = Utc::now();
    let deck = deck::ActiveModel {
        user_id: Set(user_id),
        game: Set(game.to_string()),
        folder_id: Set(folder_id),
        name: Set(name),
        description: Set(description),
        format: Set(format),
        is_public: Set(false),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&state.db)
    .await?;

    // Seed the default sections so the new deck has a ready structure to sort into. Each
    // carries its maybeboard flag from the table, so the seeded `Maybeboard` starts outside
    // the deck proper (issue #570).
    let sections: Vec<deck_section::ActiveModel> = DEFAULT_SECTIONS
        .iter()
        .enumerate()
        .map(|(i, (name, is_maybeboard))| deck_section::ActiveModel {
            deck_id: Set(deck.id),
            name: Set((*name).to_string()),
            position: Set(i as i32),
            is_maybeboard: Set(*is_maybeboard),
            created_at: Set(now),
            updated_at: Set(now),
            ..Default::default()
        })
        .collect();
    DeckSection::insert_many(sections).exec(&state.db).await?;

    Ok(deck)
}

/// Update deck
///
/// `PUT /api/decks/{game}/{deck_id}` -> replace the deck's editable metadata
/// (name/description/format). Folder + sharing are separate endpoints.
#[utoipa::path(
    put,
    path = "/api/decks/{game}/{deck_id}",
    tag = "Decks",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("deck_id" = i32, Path, description = "Deck id"),
    ),
    request_body = UpdateDeckRequest,
    responses(
        (status = 200, description = "The updated deck header.", body = DeckResponse),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, or the deck is not the caller's."),
        (status = 422, description = "Blank/oversized name."),
    ),
)]
pub async fn update_deck(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, deck_id)): Path<(String, i32)>,
    JsonBody(payload): JsonBody<UpdateDeckRequest>,
) -> Result<Json<DeckResponse>, AppError> {
    require_game(&game)?;
    let deck = load_deck(&state, user.id, &game, deck_id).await?;
    let updated = update_deck_meta(&state, deck, payload).await?;
    Ok(Json(deck_header(&state.db, &updated).await?))
}

/// Replace a deck's editable metadata (name required; a blank description/format clears
/// it) and bump its `updated_at`, returning the updated row.
///
/// The core behind [`update_deck`], shared with the MCP `update_deck` tool (which fills
/// the fields it was not given from the loaded row, so a partial edit leaves them as they
/// were). The caller has already proved the deck is theirs ([`load_deck`]).
pub(crate) async fn update_deck_meta(
    state: &AppState,
    deck: deck::Model,
    request: UpdateDeckRequest,
) -> Result<deck::Model, AppError> {
    let name = validate_name(&request.name, "name", MAX_DECK_NAME)?;
    let description = validate_optional(request.description, "description", MAX_DECK_DESCRIPTION)?;
    let format = validate_optional(request.format, "format", MAX_FORMAT)?;

    let mut active: deck::ActiveModel = deck.into();
    active.name = Set(name);
    active.description = Set(description);
    active.format = Set(format);
    active.updated_at = Set(Utc::now());
    Ok(active.update(&state.db).await?)
}

/// Delete deck
///
/// `DELETE /api/decks/{game}/{deck_id}` -> delete the deck (its sections, cards and snapshots
/// cascade away). Idempotent-ish: a deck that isn't the caller's is a `404`.
#[utoipa::path(
    delete,
    path = "/api/decks/{game}/{deck_id}",
    tag = "Decks",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("deck_id" = i32, Path, description = "Deck id"),
    ),
    responses(
        (status = 204, description = "The deck (and its sections, cards and snapshots) was deleted."),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, or the deck is not the caller's."),
    ),
)]
pub async fn delete_deck(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, deck_id)): Path<(String, i32)>,
) -> Result<StatusCode, AppError> {
    require_game(&game)?;
    let deck = load_deck(&state, user.id, &game, deck_id).await?;
    delete_deck_row(&state, &deck).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Delete a deck row; its sections, cards and snapshots cascade away with it (the FKs'
/// `ON DELETE CASCADE`).
///
/// The core behind [`delete_deck`], shared with the MCP `delete_deck` tool. The caller has
/// already proved the deck is theirs ([`load_deck`]) — this deletes by id alone.
pub(crate) async fn delete_deck_row(state: &AppState, deck: &deck::Model) -> Result<(), AppError> {
    Deck::delete_by_id(deck.id).exec(&state.db).await?;
    Ok(())
}

/// Move deck to folder
///
/// `PUT /api/decks/{game}/{deck_id}/folder` -> move the deck into a folder, or `null` to
/// loosen it. A non-null `folder_id` must be one of the caller's folders (`404` otherwise).
#[utoipa::path(
    put,
    path = "/api/decks/{game}/{deck_id}/folder",
    tag = "Decks",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("deck_id" = i32, Path, description = "Deck id"),
    ),
    request_body = MoveDeckFolderRequest,
    responses(
        (status = 200, description = "The deck header, with its new (or cleared) folder.", body = DeckResponse),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, the deck is not the caller's, or `folder_id` is not one of the caller's folders."),
    ),
)]
pub async fn move_deck_to_folder(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, deck_id)): Path<(String, i32)>,
    JsonBody(payload): JsonBody<MoveDeckFolderRequest>,
) -> Result<Json<DeckResponse>, AppError> {
    require_game(&game)?;
    let deck = load_deck(&state, user.id, &game, deck_id).await?;
    let updated = set_deck_folder(&state, deck, payload.folder_id).await?;
    Ok(Json(deck_header(&state.db, &updated).await?))
}

/// File `deck` under folder `folder_id`, or loosen it with `None`, and bump its
/// `updated_at`, returning the updated row. A `Some` folder must be one of the deck owner's
/// folders for the deck's game — `404` ("folder not found") otherwise, nothing written.
///
/// The core behind [`move_deck_to_folder`]. The caller has already proved the deck is
/// theirs ([`load_deck`]), so the folder is checked against the deck's own owner and game.
pub(crate) async fn set_deck_folder(
    state: &AppState,
    deck: deck::Model,
    folder_id: Option<i32>,
) -> Result<deck::Model, AppError> {
    let folder_id = resolve_folder_ref(state, deck.user_id, &deck.game, folder_id).await?;

    let mut active: deck::ActiveModel = deck.into();
    active.folder_id = Set(folder_id);
    active.updated_at = Set(Utc::now());
    Ok(active.update(&state.db).await?)
}

/// Set deck visibility
///
/// `PUT /api/decks/{game}/{deck_id}/visibility` -> enable/disable public sharing. Enabling
/// requires a username first (a public deck is addressed by handle) — else `409`, which the
/// SPA branches on to prompt the username step. Mirrors the collection visibility toggle.
#[utoipa::path(
    put,
    path = "/api/decks/{game}/{deck_id}/visibility",
    tag = "Decks",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("deck_id" = i32, Path, description = "Deck id"),
    ),
    request_body = SetDeckVisibilityRequest,
    responses(
        (status = 200, description = "The deck's new sharing state (public flag + owner handle).", body = DeckVisibility),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, or the deck is not the caller's."),
        (status = 409, description = "Enabling public sharing without a username set."),
    ),
)]
pub async fn set_deck_visibility(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, deck_id)): Path<(String, i32)>,
    JsonBody(payload): JsonBody<SetDeckVisibilityRequest>,
) -> Result<Json<DeckVisibility>, AppError> {
    require_game(&game)?;
    let deck = load_deck(&state, user.id, &game, deck_id).await?;
    Ok(Json(
        set_deck_visibility_for(&state, &user, deck, payload.public).await?,
    ))
}

/// Make `deck` public or private — refusing to make it public before `user` has a username
/// (`409`) — bump its `updated_at`, and return the new sharing state.
///
/// The core behind [`set_deck_visibility`], shared with the MCP `set_sharing` tool. The
/// caller has already proved the deck is `user`'s ([`load_deck`]), so a foreign deck is the
/// load's `404`, answered before the username check.
pub(crate) async fn set_deck_visibility_for(
    state: &AppState,
    user: &crate::entities::user::Model,
    deck: deck::Model,
    public: bool,
) -> Result<DeckVisibility, AppError> {
    if public && user.username.is_none() {
        return Err(AppError::Conflict(
            "set a username before making a deck public".to_string(),
        ));
    }

    let mut active: deck::ActiveModel = deck.into();
    active.is_public = Set(public);
    active.updated_at = Set(Utc::now());
    active.update(&state.db).await?;

    Ok(DeckVisibility {
        public,
        handle: crate::auth::username::handle_of(user),
    })
}
