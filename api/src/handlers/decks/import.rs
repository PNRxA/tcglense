//! Create a deck from an Archidekt/Moxfield link or uploaded deck export.

use axum::{Json, extract::State};
use sea_orm::{ConnectionTrait, TransactionTrait};

use crate::auth::extractor::WritableUser;
use crate::collection_import::{ProgressReporter, Provider, ProviderContext};
use crate::deck_import;
use crate::error::AppError;
use crate::extract::{JsonBody, Path};
use crate::handlers::shared::require_game;
use crate::state::AppState;

use super::{DeckImportRequest, DeckImportResponse, deck_header, validate_name};

/// Maximum decoded file contents accepted in the JSON import body. The router applies
/// the same 16 MiB cap to the encoded request; this second check keeps the parser bound
/// explicit and produces a useful validation error.
pub const MAX_DECK_UPLOAD_BYTES: usize = 16 * 1024 * 1024;

/// Import deck
///
/// `POST /api/decks/{game}/import` creates a new deck from either a public provider URL
/// (`source`) or uploaded CSV/plain-text contents (`contents` + `format`). Provider
/// boards/categories become deck sections; generic Mainboard rows are optionally filed
/// into preset type sections. The fetch/parse, card resolution, and straight insert run
/// inline; no collection reconcile/job queue is involved.
#[utoipa::path(
    post,
    path = "/api/decks/{game}/import",
    tag = "Decks",
    security(("api_key" = [])),
    params(("game" = String, Path, description = "Game id slug, e.g. `mtg`")),
    request_body = DeckImportRequest,
    responses(
        (status = 200, description = "The created deck header and card-match summary.", body = DeckImportResponse),
        (status = 401, description = "Missing or invalid API key."),
        (status = 403, description = "API key is read-only."),
        (status = 404, description = "Unknown game or no public deck at the provider id."),
        (status = 422, description = "Invalid source/file/provider, empty deck, or no catalog matches."),
        (status = 502, description = "The provider denied or failed the request."),
        (status = 503, description = "The provider repeatedly rate-limited the request."),
    ),
)]
pub async fn import_deck(
    State(state): State<AppState>,
    WritableUser(user): WritableUser,
    Path(game): Path<String>,
    JsonBody(payload): JsonBody<DeckImportRequest>,
) -> Result<Json<DeckImportResponse>, AppError> {
    Ok(Json(
        import_deck_for(&state, user.id, &game, payload).await?,
    ))
}

/// The body of [`import_deck`], shared with the MCP `import_deck` tool: the provider and
/// game checks, the live-import gate, the 16 MiB contents bound, the parse or fetch, and
/// the all-or-nothing create (the 2000-row cap and the deck cap are
/// [`deck_import::create_deck_from_rows`]'), answered with the new deck's header.
pub(crate) async fn import_deck_for(
    state: &AppState,
    user_id: i32,
    game: &str,
    payload: DeckImportRequest,
) -> Result<DeckImportResponse, AppError> {
    let plan = plan_deck_import(state, user_id, game, payload).await?;
    finish_deck_import(&state.db, user_id, game, plan).await
}

/// The read half of [`import_deck_for`]: every check, the parse or fetch, and the resolution
/// ([`deck_import::plan_deck_from_rows`]) — nothing written. The MCP `import_deck` preview
/// runs this on the pool, then [`finish_deck_import`] inside the transaction it rolls back.
pub(crate) async fn plan_deck_import(
    state: &AppState,
    user_id: i32,
    game: &str,
    payload: DeckImportRequest,
) -> Result<deck_import::PlannedDeckImport, AppError> {
    require_game(game)?;
    let provider = Provider::from_id(&payload.provider).ok_or_else(|| {
        AppError::Validation(format!(
            "unknown deck provider '{}'",
            payload.provider.trim()
        ))
    })?;
    if !provider.supports_game(game) {
        return Err(AppError::Validation(format!(
            "{} deck import is not available for '{game}'",
            provider.label()
        )));
    }

    let auto_categorize = payload.auto_categorize;
    let parsed = match (payload.source, payload.contents) {
        (Some(source), None) => {
            // Match the collection link-import gate exactly: Moxfield remains upload-only
            // until its explicitly approved User-Agent path is enabled, and the phone apps
            // (Mythic Tools, ManaBox) have no API to fetch from at all.
            if !provider.network_import_enabled() {
                let why = if provider.file_only() {
                    "isn't available — the app has no public API"
                } else {
                    "is temporarily unavailable"
                };
                return Err(AppError::Validation(format!(
                    "{} live import {why}; upload a deck CSV or text export instead",
                    provider.label()
                )));
            }
            let deck_id = deck_import::parse_source(provider, &source)?;
            let progress = ProgressReporter::default();
            let context = ProviderContext {
                http: &state.http,
                limiters: state.imports.limiters(),
                settings: state.imports.settings(),
                progress: &progress,
            };
            deck_import::fetch_deck(provider, &context, &deck_id).await?
        }
        (None, Some(contents)) => {
            if contents.is_empty() {
                return Err(AppError::Validation(
                    "no deck file was uploaded".to_string(),
                ));
            }
            if contents.len() > MAX_DECK_UPLOAD_BYTES {
                return Err(AppError::Validation(format!(
                    "deck file is too large (limit is {} MiB)",
                    MAX_DECK_UPLOAD_BYTES / 1024 / 1024
                )));
            }
            let format = payload.format.ok_or_else(|| {
                AppError::Validation("an uploaded deck needs a file format".to_string())
            })?;
            if provider == Provider::Archidekt && format == deck_import::DeckImportFileFormat::Text
            {
                return Err(AppError::Validation(
                    "Archidekt deck uploads must use its CSV export".to_string(),
                ));
            }
            let name = match payload.name {
                Some(name) => validate_name(&name, "name", 200)?,
                None => format!("Imported {} deck", provider.label()),
            };
            deck_import::parse_file(provider, format, name, contents.as_bytes())?
        }
        (Some(_), Some(_)) => {
            return Err(AppError::Validation(
                "provide either a deck source link or uploaded contents, not both".to_string(),
            ));
        }
        (None, None) => {
            return Err(AppError::Validation(
                "provide a deck source link or uploaded contents".to_string(),
            ));
        }
    };

    Ok(deck_import::plan_deck_from_rows(&state.db, user_id, game, parsed, auto_categorize).await?)
}

/// The write half of [`import_deck_for`]: the planned deck inserted on `db` (its own
/// transaction — a savepoint when `db` is one) and answered with its header, read through
/// `db` too.
pub(crate) async fn finish_deck_import<C: ConnectionTrait + TransactionTrait>(
    db: &C,
    user_id: i32,
    game: &str,
    plan: deck_import::PlannedDeckImport,
) -> Result<DeckImportResponse, AppError> {
    let created = deck_import::insert_planned_deck(db, user_id, game, plan).await?;
    // The header is re-derived rather than built from `created.card_count`: an import is
    // exactly the moment a deck gains a commander, and the list the SPA returns to must
    // agree with what it would have fetched.
    Ok(DeckImportResponse {
        deck: deck_header(db, &created.deck).await?,
        provider: created.provider.as_str().to_string(),
        total_rows: created.total_rows,
        matched_cards: created.matched_cards,
        unmatched_cards: created.unmatched_cards,
        unmatched_sample: created.unmatched_sample,
    })
}
