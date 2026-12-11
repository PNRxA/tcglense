//! The six snapshot routes, each a thin wrapper over a core in this module's siblings: prove the
//! game, `load_deck` (a foreign deck is the uniform 404), then the core. Reads take
//! [`AuthUser`] (a read-only key may list, read and diff); writes take [`WritableUser`].

use axum::{Json, extract::State, http::StatusCode};

use crate::auth::extractor::{AuthUser, WritableUser};
use crate::error::AppError;
use crate::extract::{JsonBody, Path};
use crate::handlers::shared::{DataBody, require_game};
use crate::state::AppState;

use super::super::load_deck;
use super::{
    CreateDeckSnapshotRequest, DeckSnapshotDetail, DeckSnapshotDiff, DeckSnapshotRestore,
    DeckSnapshotSummary, delete_deck_snapshot, list_deck_snapshots, load_snapshot,
    restore_deck_snapshot, snapshot_deck_detail, snapshot_diff_for, take_deck_snapshot,
};

/// List deck snapshots
///
/// `GET /api/decks/{game}/{deck_id}/snapshots` -> the deck's snapshots, newest first, without
/// their contents (`{ data: DeckSnapshotSummary[] }`). At most 25 `manual` + 5 `auto` + 5
/// `assistant`.
#[utoipa::path(
    get,
    path = "/api/decks/{game}/{deck_id}/snapshots",
    tag = "Decks",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("deck_id" = i32, Path, description = "Deck id"),
    ),
    responses(
        (status = 200, description = "The deck's snapshots, newest first.", body = DataBody<Vec<DeckSnapshotSummary>>),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Unknown game, or the deck is not the caller's."),
    ),
)]
pub async fn list_snapshots(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path((game, deck_id)): Path<(String, i32)>,
) -> Result<Json<DataBody<Vec<DeckSnapshotSummary>>>, AppError> {
    require_game(&game)?;
    let deck = load_deck(&state, user.id, &game, deck_id).await?;
    Ok(Json(DataBody {
        data: list_deck_snapshots(&state, &deck).await?,
    }))
}

/// Take deck snapshot
///
/// `POST /api/decks/{game}/{deck_id}/snapshots` -> freeze the deck's sections and cards as they
/// are now, with an optional `label` (send `{}` for none). `422` for a label over 100
/// characters, or when the deck already keeps 25 manual snapshots (delete one first).
#[utoipa::path(
    post,
    path = "/api/decks/{game}/{deck_id}/snapshots",
    tag = "Decks",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("deck_id" = i32, Path, description = "Deck id"),
    ),
    request_body = CreateDeckSnapshotRequest,
    responses(
        (status = 200, description = "The new snapshot (origin `manual`).", body = DeckSnapshotSummary),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, or the deck is not the caller's."),
        (status = 422, description = "Oversized label, the deck's 25 manual snapshots are all in use, or the deck can't be snapshotted (past the section cap)."),
    ),
)]
pub async fn create_deck_snapshot(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, deck_id)): Path<(String, i32)>,
    JsonBody(payload): JsonBody<CreateDeckSnapshotRequest>,
) -> Result<Json<DeckSnapshotSummary>, AppError> {
    require_game(&game)?;
    let deck = load_deck(&state, user.id, &game, deck_id).await?;
    Ok(Json(
        take_deck_snapshot(&state, &deck, payload.label).await?,
    ))
}

/// Get deck snapshot
///
/// `GET /api/decks/{game}/{deck_id}/snapshots/{snapshot_id}` -> the snapshot read as a deck: the
/// deck detail shape (current header, the snapshot's sections and cards resolved against the
/// live catalog) plus the cards that no longer resolve, by name. `404` when the snapshot isn't
/// this deck's.
#[utoipa::path(
    get,
    path = "/api/decks/{game}/{deck_id}/snapshots/{snapshot_id}",
    tag = "Decks",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("deck_id" = i32, Path, description = "Deck id"),
        ("snapshot_id" = i32, Path, description = "Snapshot id (must be this deck's)"),
    ),
    responses(
        (status = 200, description = "The snapshot as a deck.", body = DeckSnapshotDetail),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Unknown game, the deck is not the caller's, or the snapshot is not this deck's."),
    ),
)]
pub async fn get_snapshot(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path((game, deck_id, snapshot_id)): Path<(String, i32, i32)>,
) -> Result<Json<DeckSnapshotDetail>, AppError> {
    require_game(&game)?;
    let deck = load_deck(&state, user.id, &game, deck_id).await?;
    let snapshot = load_snapshot(&state, deck.id, snapshot_id).await?;
    let handle = crate::auth::username::handle_of(&user);
    let (detail, missing) = snapshot_deck_detail(&state, &deck, &snapshot, handle).await?;
    Ok(Json(DeckSnapshotDetail {
        snapshot: DeckSnapshotSummary::from(&snapshot),
        deck: detail,
        missing,
    }))
}

/// Diff deck against snapshot
///
/// `GET /api/decks/{game}/{deck_id}/snapshots/{snapshot_id}/diff` -> what changed since the
/// snapshot: the deck diff with the snapshot as `base` and the deck now as `other` (folded by
/// card name across printings and finishes, finish-only changes their own kind, maybeboards
/// per section only). `404` when the snapshot isn't this deck's.
#[utoipa::path(
    get,
    path = "/api/decks/{game}/{deck_id}/snapshots/{snapshot_id}/diff",
    tag = "Decks",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("deck_id" = i32, Path, description = "Deck id"),
        ("snapshot_id" = i32, Path, description = "Snapshot id (must be this deck's)"),
    ),
    responses(
        (status = 200, description = "The differences from the snapshot (base) to the deck now (other).", body = DeckSnapshotDiff),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Unknown game, the deck is not the caller's, or the snapshot is not this deck's."),
    ),
)]
pub async fn diff_snapshot(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path((game, deck_id, snapshot_id)): Path<(String, i32, i32)>,
) -> Result<Json<DeckSnapshotDiff>, AppError> {
    require_game(&game)?;
    let deck = load_deck(&state, user.id, &game, deck_id).await?;
    Ok(Json(
        snapshot_diff_for(&state, &user, &deck, snapshot_id).await?,
    ))
}

/// Restore deck snapshot
///
/// `POST /api/decks/{game}/{deck_id}/snapshots/{snapshot_id}/restore` -> replace the deck's
/// sections and cards with the snapshot's, in one transaction that first takes an automatic
/// snapshot of the current state (returned as `undo_snapshot` — restore it to undo). The deck
/// keeps its id, name, format, description, folder and sharing. Cards that no longer resolve are
/// skipped and listed in `skipped`. `404` when the snapshot isn't this deck's.
#[utoipa::path(
    post,
    path = "/api/decks/{game}/{deck_id}/snapshots/{snapshot_id}/restore",
    tag = "Decks",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("deck_id" = i32, Path, description = "Deck id"),
        ("snapshot_id" = i32, Path, description = "Snapshot id (must be this deck's)"),
    ),
    responses(
        (status = 200, description = "The restored deck's header, the automatic undo snapshot, and anything skipped.", body = DeckSnapshotRestore),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, the deck is not the caller's, or the snapshot is not this deck's."),
        (status = 422, description = "The deck can't be snapshotted for the undo (past the section cap); nothing was written."),
    ),
)]
pub async fn restore_snapshot(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, deck_id, snapshot_id)): Path<(String, i32, i32)>,
) -> Result<Json<DeckSnapshotRestore>, AppError> {
    require_game(&game)?;
    let deck = load_deck(&state, user.id, &game, deck_id).await?;
    Ok(Json(
        restore_deck_snapshot(&state, &deck, snapshot_id).await?,
    ))
}

/// Delete deck snapshot
///
/// `DELETE /api/decks/{game}/{deck_id}/snapshots/{snapshot_id}` -> delete one snapshot (manual or
/// automatic). The deck is untouched. `404` when the snapshot isn't this deck's.
#[utoipa::path(
    delete,
    path = "/api/decks/{game}/{deck_id}/snapshots/{snapshot_id}",
    tag = "Decks",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("deck_id" = i32, Path, description = "Deck id"),
        ("snapshot_id" = i32, Path, description = "Snapshot id (must be this deck's)"),
    ),
    responses(
        (status = 204, description = "The snapshot was deleted."),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game, the deck is not the caller's, or the snapshot is not this deck's."),
    ),
)]
pub async fn delete_snapshot(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path((game, deck_id, snapshot_id)): Path<(String, i32, i32)>,
) -> Result<StatusCode, AppError> {
    require_game(&game)?;
    let deck = load_deck(&state, user.id, &game, deck_id).await?;
    delete_deck_snapshot(&state, &deck, snapshot_id).await?;
    Ok(StatusCode::NO_CONTENT)
}
