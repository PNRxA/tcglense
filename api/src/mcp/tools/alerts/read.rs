//! `list_price_alerts`: the caller's price alerts for a game, a page at a time, through the
//! REST list's core ([`alert_rows_for`] — every alert of the user's, most-recently-updated
//! first, bounded by the per-user cap) and its response builder ([`build_alert_responses`]),
//! which dresses only the page answered. Beside them, whether any delivery channel would
//! carry a notification ([`Delivery`]) — booleans, never the settings.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::alerts::{MAX_ALERTS_PER_USER, alert_rows_for, build_alert_responses};

use super::super::{ToolContext, ToolFailure, input_schema, read_only, resolve_game};
use super::{AlertSummary, Delivery};

pub const LIST_NAME: &str = "list_price_alerts";
/// Alerts per page when the call names no `limit`.
pub const DEFAULT_LIMIT: u8 = 25;
/// Most alerts one page returns.
pub const MAX_LIMIT: u8 = 100;
/// Highest `page` accepted (the per-user cap fits in far fewer).
pub const MAX_PAGE: u32 = 1_000;

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct ListPriceAlertsInput {
    /// Alerts per page (1–100, default 25).
    #[schemars(range(min = 1, max = 100))]
    #[serde(default)]
    #[schemars(with = "u8")]
    pub limit: Option<u8>,
    /// Which page (1-based, default 1), most recently changed first.
    #[schemars(range(min = 1, max = 1000))]
    #[serde(default)]
    #[schemars(with = "u32")]
    pub page: Option<u32>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ListPriceAlertsOutput {
    /// This page's alerts, most recently changed first.
    pub alerts: Vec<AlertSummary>,
    pub page: u64,
    /// How many alerts the user has for this game in all.
    pub total: u64,
    /// Whether a later page has more.
    pub has_more: bool,
    /// Whether an alert can reach the user at all.
    pub delivery: Delivery,
}

pub fn list_tool() -> Tool {
    Tool::new(
        LIST_NAME,
        format!(
            "List the user's price alerts, most recently changed first, a page at a time \
             (`limit` 1–{MAX_LIMIT}, default {DEFAULT_LIMIT}; `total` and `has_more` say how \
             many in all). Each alert has its `alert_id`, what it watches (a card or a sealed \
             product: its `id` — the card_id or product_id — name, set, current USD price for \
             the alert's finish, and page link; `in_catalog: false` means the item left the \
             catalog and the alert can never fire, only be deleted), the finish, the \
             direction (\"below\" fires at or under the threshold, \"above\" at or over), the \
             USD threshold, whether it is enabled, and whether it has triggered (it notifies \
             once per crossing and re-arms when the price crosses back). Prices are USD \
             only. `delivery` says, as booleans only, whether Discord, Telegram or email \
             would deliver a notification: when `any_channel_enabled` is false no alert can \
             reach the user until they set a channel up on the alerts page in the TCGLense \
             app (`settings_url`) — notification settings cannot be read or changed here. A \
             user can have at most {MAX_ALERTS_PER_USER} alerts."
        ),
        input_schema::<ListPriceAlertsInput>(),
    )
    .with_title("List price alerts")
    .with_annotations(read_only("List price alerts"))
}

pub async fn list(
    ctx: &ToolContext<'_>,
    input: ListPriceAlertsInput,
) -> Result<ListPriceAlertsOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let limit = usize::from(input.limit.unwrap_or(DEFAULT_LIMIT));
    if !(1..=usize::from(MAX_LIMIT)).contains(&limit) {
        return Err(ToolFailure::new(format!(
            "limit must be between 1 and {MAX_LIMIT}"
        )));
    }
    let page = input.page.unwrap_or(1);
    if !(1..=MAX_PAGE).contains(&page) {
        return Err(ToolFailure::new(format!(
            "page must be between 1 and {MAX_PAGE}"
        )));
    }

    // At most the per-user cap of rows, undressed; only the page is dressed (one catalog
    // read per target kind).
    let rows: Vec<_> = alert_rows_for(ctx.state, ctx.principal.user.id)
        .await?
        .into_iter()
        .filter(|alert| alert.game == game)
        .collect();
    let total = rows.len();
    let start = (page as usize - 1).saturating_mul(limit).min(total);
    let end = start.saturating_add(limit).min(total);
    let page_rows: Vec<_> = rows.into_iter().skip(start).take(end - start).collect();
    let alerts = build_alert_responses(ctx.state, page_rows)
        .await?
        .into_iter()
        .map(|alert| AlertSummary::of(ctx, alert))
        .collect();

    Ok(ListPriceAlertsOutput {
        alerts,
        page: u64::from(page),
        total: total as u64,
        has_more: end < total,
        delivery: Delivery::read(ctx).await?,
    })
}
