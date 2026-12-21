//! What a display shows: send it a card, clear it, and preview the exact raster it would get.
//! All `SessionUser`. A send stores the intent and wakes the display's waiting poll; nothing is
//! rendered until the device (or a preview) asks. The preview renders, so it is in the
//! per-user `Analytics` class like the printer's.

use axum::{Json, extract::State};
use base64::Engine;
use chrono::Utc;

use super::{
    dto::{CardDisplayInfo, CardDisplayPreview, CardDisplayPreviewQuery, SendDisplayCardRequest},
    manage::{display_not_found, info_of, require_display},
};
use crate::{
    auth::extractor::SessionUser,
    card_displays::{
        panel::DEFAULT_PANEL,
        raster::{raster_for, require_image},
        states::{self, Intent},
    },
    entities::card,
    error::AppError,
    extract::{JsonBody, Path, Query},
    handlers::shared::{load_card, require_game},
    mcp::tools::DEFAULT_GAME,
    printers::print::MAX_CARD_ID_CHARS,
    state::AppState,
};

/// The catalog row a request names: `422` for a malformed id, `404` for an unknown game or
/// card.
async fn named_card(state: &AppState, game: &str, card_id: &str) -> Result<card::Model, AppError> {
    let card_id = card_id.trim();
    if card_id.is_empty() || card_id.chars().count() > MAX_CARD_ID_CHARS {
        return Err(AppError::Validation(format!(
            "card_id must be 1 to {MAX_CARD_ID_CHARS} characters"
        )));
    }
    require_game(game)?;
    load_card(state, game, card_id).await
}

/// Store the intent (`None` clears), wake the display, answer its new shape.
async fn set_current(
    state: &AppState,
    id: i32,
    user_id: i32,
    intent: Option<Intent>,
) -> Result<Json<CardDisplayInfo>, AppError> {
    if !states::set_card(&state.db, id, user_id, intent.as_ref()).await? {
        return Err(display_not_found());
    }
    state.device_signals.wake(id);
    let device = require_display(state, id, user_id).await?;
    Ok(Json(info_of(state, device).await?))
}

/// `PUT /api/card-displays/{id}/card` — make this the display's card, replacing whatever it
/// had. Refused for a face the card doesn't have, or a card with no image (`no_image`).
pub async fn send_card(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
    Path(id): Path<i32>,
    JsonBody(body): JsonBody<SendDisplayCardRequest>,
) -> Result<Json<CardDisplayInfo>, AppError> {
    require_display(&state, id, user.id).await?;
    let card = named_card(&state, body.game.trim(), &body.card_id).await?;
    let face = body.face.unwrap_or(0);
    require_image(&card, face)?;
    let intent = Intent {
        game: card.game,
        card_id: card.external_id,
        face,
        sent_at: Utc::now(),
    };
    set_current(&state, id, user.id, Some(intent)).await
}

/// `DELETE /api/card-displays/{id}/card` — nothing to show: the display draws its idle screen
/// on its next check. Idempotent.
pub async fn clear_card(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
    Path(id): Path<i32>,
) -> Result<Json<CardDisplayInfo>, AppError> {
    set_current(&state, id, user.id, None).await
}

/// `GET /api/card-displays/{id}/preview?game=&card_id=&face=` — the raster the display would
/// get for that card, or for its current one with no parameters (`404` when it has none), on
/// the panel it last reported ([`DEFAULT_PANEL`] before its first check-in).
pub async fn preview_card(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
    Path(id): Path<i32>,
    Query(query): Query<CardDisplayPreviewQuery>,
) -> Result<Json<CardDisplayPreview>, AppError> {
    require_display(&state, id, user.id).await?;
    let display = states::load(&state.db, id).await?;
    let (card, face) = match query.card_id {
        Some(card_id) => {
            let game = query.game.as_deref().map(str::trim);
            let game = game.filter(|g| !g.is_empty()).unwrap_or(DEFAULT_GAME);
            (
                named_card(&state, game, &card_id).await?,
                query.face.unwrap_or(0),
            )
        }
        None if query.game.is_some() || query.face.is_some() => {
            return Err(AppError::Validation(
                "game and face need a card_id".to_string(),
            ));
        }
        None => {
            let intent = display.intent.ok_or_else(|| {
                AppError::NotFound("this display has nothing to show".to_string())
            })?;
            (
                named_card(&state, &intent.game, &intent.card_id).await?,
                intent.face,
            )
        }
    };
    let panel = display.panel.unwrap_or(DEFAULT_PANEL);
    let raster = raster_for(&state, &card, face, panel).await?;
    let (upright_width, upright_height) = panel.upright();
    Ok(Json(CardDisplayPreview {
        width: panel.width,
        height: panel.height,
        bits: panel.bits,
        rotation: panel.rotation,
        upright_width,
        upright_height,
        raster: base64::engine::general_purpose::STANDARD.encode(raster.as_slice()),
    }))
}
