//! The price-alert tools: the user's alert **rules** — `list_price_alerts` reads them,
//! `create_price_alert`, `update_price_alert` and `delete_price_alert` change them — through
//! the REST alert handlers' own cores in [`crate::handlers::alerts`] (`alert_rows_for` +
//! `build_alert_responses`, `create_alert_for`, `update_alert_for`, `delete_alert_for`), so
//! the validators, the per-user cap, the `load_alert` ownership check and the edge-trigger
//! re-arm hold here unchanged.
//!
//! The delivery **channels** — the Discord webhook URL, the Telegram bot token and chat id,
//! the email opt-in, and the release heads-up opt-ins on the same `alert_channels` row — are
//! deliberately **not** reachable here in any form: they hold delivery credentials, and stay
//! session-only on REST. The tools only say, as booleans from
//! [`crate::handlers::alerts::delivery_status_for`], *whether* a channel would deliver, and
//! where in the app the user sets one up ([`Delivery`]); no credential, chat id or email
//! address is ever read into a tool result.
//!
//! The REST alert routes ride the per-user General bucket, as `/api/mcp` itself does, so no
//! stricter class is charged in-tool. The three writes are refused by `server.rs`'s dispatch
//! for a read-only credential before they run, and each ends with [`ALERT_CONFIRMATION`].

pub mod read;
pub mod write;

use rmcp::schemars::JsonSchema;
use sea_orm::prelude::DateTimeUtc;
use serde::{Deserialize, Serialize};

use crate::handlers::alerts::{AlertResponse, DeliveryStatus, delivery_status_for};

use super::{ToolContext, ToolFailure};

/// The sentence every price-alert write tool's description ends with: the user sees the
/// alert — the item, its finish, the direction and the USD threshold, and for a change or
/// deletion which existing alert — and confirms it first.
pub const ALERT_CONFIRMATION: &str = "Only call this after showing the user the alert — the \
     card or sealed product (name, set), the finish, the direction and the threshold in USD, \
     and for a change or deletion which existing alert (its alert_id and current settings) — \
     and getting their explicit confirmation.";

/// The app page where the user manages alerts and sets up their delivery channels.
pub(crate) fn alerts_page(ctx: &ToolContext<'_>) -> String {
    format!(
        "{}/alerts",
        ctx.state.config.public_site_url.trim_end_matches('/')
    )
}

/// What [`Delivery::note`] says when no channel delivers.
pub const NO_CHANNEL_NOTE: &str = "No notification channel is set up, so no alert can reach \
     the user yet: tell them to set up Discord, Telegram or email on the alerts page in the \
     TCGLense app (settings_url). A met alert stays armed and notifies once a channel works. \
     This connection cannot read or change notification settings.";

/// A USD amount argument: a decimal string ("12.50", "$12.50") or a JSON number (12.5).
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(untagged)]
pub enum UsdAmount {
    Number(f64),
    Text(String),
}

impl UsdAmount {
    /// The amount as the decimal string the REST body carries (a leading `$` dropped); the
    /// core's `normalize_threshold` validates and normalises it.
    pub fn to_threshold(&self) -> String {
        match self {
            Self::Number(n) => n.to_string(),
            Self::Text(text) => {
                let text = text.trim();
                text.strip_prefix('$').unwrap_or(text).trim().to_string()
            }
        }
    }
}

/// A price alert as the tools report it.
#[derive(Debug, Serialize)]
pub struct AlertSummary {
    /// The id update_price_alert and delete_price_alert take.
    pub alert_id: i32,
    pub game: String,
    pub target: AlertTargetSummary,
    /// "nonfoil", "foil" or "etched" (etched is card-only).
    pub finish: String,
    /// "below" (fires when the price is at or under the threshold) or "above" (at or over).
    pub direction: String,
    /// The threshold, USD, as a 2-dp decimal string.
    pub threshold_usd: String,
    /// Whether the alert is checked at all (a paused alert never fires).
    pub enabled: bool,
    /// Whether it has fired and is waiting for the price to cross back before it can fire
    /// again (it notifies once per crossing, never every check).
    pub triggered: bool,
    pub last_triggered_at: Option<DateTimeUtc>,
    /// The price that last fired it, USD.
    pub last_price_usd: Option<String>,
    pub created_at: DateTimeUtc,
}

/// What an alert watches.
#[derive(Debug, Serialize)]
pub struct AlertTargetSummary {
    /// "card" or "product" (a sealed product).
    pub kind: String,
    /// The card's `card_id` (search_cards) or the product's `product_id` (search_products);
    /// `null` when the item is no longer in the catalog.
    pub id: Option<String>,
    pub name: String,
    pub set_code: Option<String>,
    /// The item's current market price for the alert's finish, USD (`null` if unpriced).
    pub current_price_usd: Option<String>,
    /// `false` when the item has left the catalog: the alert can never fire, only be deleted.
    pub in_catalog: bool,
    /// An absolute link to the item's page on the site (`null` when not in the catalog).
    pub url: Option<String>,
}

impl AlertSummary {
    /// Project one dressed alert (the REST list's own shape) — an orphaned target is the
    /// builder's placeholder, an empty external id.
    pub fn of(ctx: &ToolContext<'_>, alert: AlertResponse) -> Self {
        let target = alert.target;
        let in_catalog = !target.external_id.is_empty();
        let url = in_catalog.then(|| match target.kind.as_str() {
            "product" => ctx.links.product_page(&alert.game, &target.external_id),
            _ => ctx.links.card_page(&alert.game, &target.external_id),
        });
        Self {
            alert_id: alert.id,
            target: AlertTargetSummary {
                kind: target.kind,
                id: in_catalog.then_some(target.external_id),
                name: target.name,
                set_code: Some(target.set_code).filter(|code| !code.is_empty()),
                current_price_usd: target.current_price,
                in_catalog,
                url,
            },
            game: alert.game,
            finish: alert.finish,
            direction: alert.direction,
            threshold_usd: alert.threshold,
            enabled: alert.is_active,
            triggered: alert.triggered,
            last_triggered_at: alert.last_triggered_at,
            last_price_usd: alert.last_price,
            created_at: alert.created_at,
        }
    }
}

/// Whether an alert can reach the user: one boolean per channel, never its settings.
#[derive(Debug, Serialize)]
pub struct Delivery {
    pub discord: bool,
    pub telegram: bool,
    pub email: bool,
    pub any_channel_enabled: bool,
    /// How often this TCGLense checks alerts, in minutes; `null` when it does not check
    /// them at all (nothing fires).
    pub checked_every_minutes: Option<u64>,
    /// The app page where the user sets up notification channels.
    pub settings_url: String,
    /// Set when no channel delivers: what to tell the user.
    pub note: Option<&'static str>,
}

impl Delivery {
    fn of(ctx: &ToolContext<'_>, status: DeliveryStatus) -> Self {
        let config = &ctx.state.config;
        Self {
            discord: status.discord,
            telegram: status.telegram,
            email: status.email,
            any_channel_enabled: status.any(),
            checked_every_minutes: config
                .alerts_enabled
                .then(|| config.alerts_interval_minutes.max(1)),
            settings_url: alerts_page(ctx),
            note: (!status.any()).then_some(NO_CHANNEL_NOTE),
        }
    }

    /// Read the calling user's delivery status.
    pub async fn read(ctx: &ToolContext<'_>) -> Result<Self, ToolFailure> {
        let status = delivery_status_for(ctx.state, ctx.principal.user.id).await?;
        Ok(Self::of(ctx, status))
    }
}

/// An `alert_id` argument as the internal id (`1..=i32::MAX`).
pub fn resolve_alert_id(alert_id: i64) -> Result<i32, ToolFailure> {
    i32::try_from(alert_id)
        .ok()
        .filter(|id| *id >= 1)
        .ok_or_else(|| ToolFailure::new("alert_id must be a positive integer"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_amount_is_a_number_or_a_decimal_string() {
        let parse = |v: serde_json::Value| serde_json::from_value::<UsdAmount>(v).unwrap();
        assert_eq!(parse(serde_json::json!(12.5)).to_threshold(), "12.5");
        assert_eq!(parse(serde_json::json!(3)).to_threshold(), "3");
        assert_eq!(parse(serde_json::json!(" $4.20 ")).to_threshold(), "4.20");
        assert_eq!(parse(serde_json::json!("7")).to_threshold(), "7");
        // The core normalises (and refuses) what the tool passes through.
        use crate::handlers::alerts::normalize_threshold;
        assert_eq!(
            normalize_threshold(&parse(serde_json::json!(12.5)).to_threshold()).unwrap(),
            "12.50"
        );
        assert!(normalize_threshold(&parse(serde_json::json!("$0")).to_threshold()).is_err());
        assert!(normalize_threshold(&parse(serde_json::json!(-1)).to_threshold()).is_err());
        assert!(normalize_threshold(&parse(serde_json::json!("1e9")).to_threshold()).is_err());
    }

    #[test]
    fn an_alert_id_must_fit_the_internal_id() {
        assert_eq!(resolve_alert_id(1).ok(), Some(1));
        assert_eq!(resolve_alert_id(i64::from(i32::MAX)).ok(), Some(i32::MAX));
        for bad in [0, -1, i64::from(i32::MAX) + 1, i64::MIN] {
            let failure = resolve_alert_id(bad).expect_err("out of range");
            assert!(failure.0.contains("alert_id"), "{bad}");
        }
    }

    #[test]
    fn the_confirmation_names_what_the_user_sees() {
        for phrase in [
            "name, set",
            "finish",
            "direction",
            "threshold in USD",
            "which existing alert",
            "explicit confirmation",
        ] {
            assert!(ALERT_CONFIRMATION.contains(phrase), "{phrase}");
        }
    }
}
