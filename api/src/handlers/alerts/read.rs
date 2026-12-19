//! Price-alert read endpoints: list the caller's alerts, and read their notification
//! channel settings. Both take [`SessionUser`] (a real session, never an API key).

use axum::{Json, extract::State};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
use serde_json::json;

use crate::auth::extractor::SessionUser;
use crate::entities::prelude::{AlertChannel, PriceAlert};
use crate::entities::{alert_channel, price_alert};
use crate::error::AppError;
use crate::move_alerts::settings::MoveColumns;
use crate::state::AppState;

use super::{AlertChannels, build_alert_responses};

/// Whether this deployment offers the email channel at all: `ALERTS_EMAIL_ENABLED` set and a
/// real email provider configured. Shared by the read + the settings write so they agree.
pub(crate) fn email_available(state: &AppState) -> bool {
    state.config.alerts_email_enabled && state.email.is_enabled()
}

/// List alerts
///
/// `GET /api/alerts` -> the caller's price alerts across all games, most-recently-updated
/// first, each dressed with its resolved target (name, set, image, current price).
pub async fn list_alerts(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
) -> Result<Json<serde_json::Value>, AppError> {
    let alerts = alert_rows_for(&state, user.id).await?;
    let responses = build_alert_responses(&state, alerts).await?;
    Ok(Json(json!({ "data": responses })))
}

/// The list's core: every alert of `user_id`'s, across all games, most-recently-updated
/// first (bounded by the per-user cap, [`super::MAX_ALERTS_PER_USER`]). Undressed — the
/// caller dresses the rows it answers with through [`build_alert_responses`] (the MCP
/// `list_price_alerts` tool dresses only the page it returns).
pub(crate) async fn alert_rows_for(
    state: &AppState,
    user_id: i32,
) -> Result<Vec<price_alert::Model>, AppError> {
    Ok(PriceAlert::find()
        .filter(price_alert::Column::UserId.eq(user_id))
        .order_by_desc(price_alert::Column::UpdatedAt)
        .order_by_desc(price_alert::Column::Id)
        .all(&state.db)
        .await?)
}

/// Which delivery channels would carry a notification for a user right now — booleans
/// only. The same "enabled **and** configured" gates [`crate::notifications::deliver_to_user`]
/// applies (email also needs the deployment to offer it, [`email_available`]). Built for the
/// MCP alert tools, which may say *whether* an alert can reach the user but never expose the
/// settings themselves: the credentials never leave this function.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct DeliveryStatus {
    pub discord: bool,
    pub telegram: bool,
    pub email: bool,
}

impl DeliveryStatus {
    /// Whether any channel delivers.
    pub(crate) fn any(self) -> bool {
        self.discord || self.telegram || self.email
    }
}

/// Read `user_id`'s [`DeliveryStatus`]: all false when they have saved no settings (no
/// settings row = nothing delivers, as in `deliver_to_user`).
pub(crate) async fn delivery_status_for(
    state: &AppState,
    user_id: i32,
) -> Result<DeliveryStatus, AppError> {
    let row = AlertChannel::find()
        .filter(alert_channel::Column::UserId.eq(user_id))
        .one(&state.db)
        .await?;
    let Some(row) = row else {
        return Ok(DeliveryStatus::default());
    };
    Ok(DeliveryStatus {
        discord: row.discord_enabled && row.discord_webhook_url.is_some(),
        telegram: row.telegram_enabled
            && row.telegram_bot_token.is_some()
            && row.telegram_chat_id.is_some(),
        email: row.email_enabled && email_available(state),
    })
}

/// Get alert channels
///
/// `GET /api/alerts/channels` -> the caller's notification delivery settings (or the empty
/// defaults when they've configured none), plus whether the email channel is available on
/// this deployment.
pub async fn get_alert_channels(
    State(state): State<AppState>,
    SessionUser(user): SessionUser,
) -> Result<Json<AlertChannels>, AppError> {
    let row = AlertChannel::find()
        .filter(alert_channel::Column::UserId.eq(user.id))
        .one(&state.db)
        .await?;
    let available = email_available(&state);
    let channels = match row {
        Some(row) => {
            let moves = MoveColumns::of(&row);
            AlertChannels {
                discord_webhook_url: row.discord_webhook_url,
                discord_enabled: row.discord_enabled,
                telegram_bot_token: row.telegram_bot_token,
                telegram_chat_id: row.telegram_chat_id,
                telegram_enabled: row.telegram_enabled,
                email_enabled: row.email_enabled,
                email_available: available,
                sld_release_enabled: row.sld_release_enabled,
                set_release_enabled: row.set_release_enabled,
                collection_move_enabled: moves.enabled,
                collection_move_percent: moves.percent,
                collection_move_window_days: moves.window_days,
                collection_move_min_price: moves.min_price,
                collection_move_direction: moves.direction,
            }
        }
        // No row yet: the free channels default to on, so filling a field just works. The
        // release and big-move subscriptions default off — a deliberate opt-in.
        None => {
            let moves = MoveColumns::defaults();
            AlertChannels {
                discord_webhook_url: None,
                discord_enabled: true,
                telegram_bot_token: None,
                telegram_chat_id: None,
                telegram_enabled: true,
                email_enabled: false,
                email_available: available,
                sld_release_enabled: false,
                set_release_enabled: false,
                collection_move_enabled: moves.enabled,
                collection_move_percent: moves.percent,
                collection_move_window_days: moves.window_days,
                collection_move_min_price: moves.min_price,
                collection_move_direction: moves.direction,
            }
        }
    };
    Ok(Json(channels))
}
