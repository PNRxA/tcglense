//! `create_price_alert` / `update_price_alert` / `delete_price_alert`: the REST alert
//! writes' cores ([`create_alert_for`], [`update_alert_for`], [`delete_alert_for`]). The
//! create runs the REST body's validators and per-user cap inside its core; an update or
//! deletion loads the alert through [`load_alert`] first — someone else's alert, another
//! game's, or an unknown id is the one `"alert not found"` — and the update's core re-arms
//! the edge-triggered latch when the condition changes, exactly as `PUT /api/alerts/{id}`.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::handlers::alerts::{
    CreateAlertRequest, MAX_ALERTS_PER_USER, MAX_THRESHOLD_CENTS, UpdateAlertRequest,
    build_alert_responses, create_alert_for, delete_alert_for, load_alert, update_alert_for,
};
use crate::state::AppState;

use super::super::products::MAX_ID_CHARS;
use super::super::{
    ToolContext, ToolFailure, check_len, input_schema, resolve_game, trimmed, write,
};
use super::{ALERT_CONFIRMATION, AlertSummary, Delivery, UsdAmount, resolve_alert_id};

pub const CREATE_NAME: &str = "create_price_alert";
pub const UPDATE_NAME: &str = "update_price_alert";
pub const DELETE_NAME: &str = "delete_price_alert";
/// Longest `finish` / `direction` argument accepted (the vocabularies are a few letters).
const MAX_WORD_CHARS: usize = 20;

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct CreatePriceAlertInput {
    /// The card to watch: its `id` from search_cards or list_printings (a specific
    /// printing). Give exactly one of card_id and product_id.
    #[schemars(length(min = 1, max = 200))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub card_id: Option<String>,
    /// The sealed product to watch: its `id` from search_products. Give exactly one of
    /// card_id and product_id.
    #[schemars(length(min = 1, max = 200))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub product_id: Option<String>,
    /// "below" (notify when the price is at or under the threshold) or "above" (at or over).
    pub direction: String,
    /// The threshold in USD, e.g. "12.50" or 12.5 (more than 0, at most 1000000).
    pub threshold_usd: UsdAmount,
    /// Which price to watch: "nonfoil" (default), "foil", or "etched" (cards only).
    #[serde(default)]
    #[schemars(with = "String")]
    pub finish: Option<String>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct UpdatePriceAlertInput {
    /// The alert's `alert_id`, as returned by list_price_alerts.
    #[schemars(range(min = 1))]
    pub alert_id: i64,
    /// A new threshold in USD, e.g. "15" or 15 (more than 0, at most 1000000).
    #[serde(default)]
    #[schemars(with = "UsdAmount")]
    pub threshold_usd: Option<UsdAmount>,
    /// A new direction: "below" or "above".
    #[serde(default)]
    #[schemars(with = "String")]
    pub direction: Option<String>,
    /// A new finish: "nonfoil", "foil", or "etched" (cards only).
    #[serde(default)]
    #[schemars(with = "String")]
    pub finish: Option<String>,
    /// false pauses the alert (it is not checked), true resumes it.
    #[serde(default)]
    #[schemars(with = "bool")]
    pub enabled: Option<bool>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct DeletePriceAlertInput {
    /// The alert's `alert_id`, as returned by list_price_alerts.
    #[schemars(range(min = 1))]
    pub alert_id: i64,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct CreatePriceAlertOutput {
    /// The new alert, as stored.
    pub alert: AlertSummary,
    /// Whether it can reach the user.
    pub delivery: Delivery,
}

#[derive(Debug, Serialize)]
pub struct UpdatePriceAlertOutput {
    /// The alert, as stored now.
    pub alert: AlertSummary,
    /// Its settings before the change.
    pub previous: AlertSettings,
    /// Whether the condition changed, so the alert was re-armed (judged afresh at the next
    /// check, and able to notify again).
    pub rearmed: bool,
}

/// An alert's editable settings.
#[derive(Debug, Serialize)]
pub struct AlertSettings {
    pub finish: String,
    pub direction: String,
    pub threshold_usd: String,
    pub enabled: bool,
}

#[derive(Debug, Serialize)]
pub struct DeletePriceAlertOutput {
    /// The alert that was deleted, as it was.
    pub deleted: AlertSummary,
}

pub fn create_tool() -> Tool {
    Tool::new(
        CREATE_NAME,
        format!(
            "Create a price alert that notifies the user when a card printing (`card_id`, \
             from search_cards or list_printings) or a sealed product (`product_id`, from \
             search_products) reaches a USD price: `direction` \"below\" fires at or under \
             `threshold_usd`, \"above\" at or over. `finish` picks which price is watched: \
             \"nonfoil\" (default), \"foil\", or \"etched\" (cards only; sealed products have \
             no etched price). Prices are USD only, and the threshold must be more than 0 \
             and at most {}. The alert notifies once when the price crosses the threshold \
             (also when it already has, at the next check) and re-arms when it crosses back. \
             A user can have at most {MAX_ALERTS_PER_USER} alerts, so past that this is \
             refused. Not idempotent: calling it again creates a second alert. Returns the \
             alert as stored and `delivery`: when `any_channel_enabled` is false, tell the \
             user it will not reach them until they set up a notification channel on the \
             alerts page in the TCGLense app (`settings_url`) — that cannot be done here. \
             {ALERT_CONFIRMATION}",
            MAX_THRESHOLD_CENTS / 100
        ),
        input_schema::<CreatePriceAlertInput>(),
    )
    .with_title("Create price alert")
    .with_annotations(write("Create price alert", false))
}

pub fn update_tool() -> Tool {
    Tool::new(
        UPDATE_NAME,
        format!(
            "Change one of the user's price alerts (`alert_id`, from list_price_alerts): any \
             of `threshold_usd` (USD, more than 0, at most {}), `direction` (\"below\" or \
             \"above\"), `finish` (\"nonfoil\", \"foil\", or \"etched\" for cards) and \
             `enabled` (false pauses it, true resumes it); what you leave out stays as it \
             is, and at least one must be given. The new values overwrite the old ones. \
             Changing the threshold, direction or finish re-arms the alert, so it is judged \
             afresh and can notify again. Its card or product cannot be changed: delete it \
             and create another. Returns the alert as stored, its previous settings and \
             whether it was re-armed. {ALERT_CONFIRMATION}",
            MAX_THRESHOLD_CENTS / 100
        ),
        input_schema::<UpdatePriceAlertInput>(),
    )
    .with_title("Update price alert")
    .with_annotations(write("Update price alert", true))
}

pub fn delete_tool() -> Tool {
    Tool::new(
        DELETE_NAME,
        format!(
            "Delete one of the user's price alerts (`alert_id`, from list_price_alerts). It \
             cannot be undone (create_price_alert makes a new one). Returns the deleted \
             alert as it was. To stop an alert for a while instead, update_price_alert \
             with `enabled: false`. {ALERT_CONFIRMATION}"
        ),
        input_schema::<DeletePriceAlertInput>(),
    )
    .with_title("Delete price alert")
    .with_annotations(write("Delete price alert", true))
}

/// A short vocabulary argument (`finish`, `direction`), trimmed and bounded; the core's own
/// validator decides whether it is a known word.
fn word<'a>(field: &str, value: &'a str) -> Result<&'a str, ToolFailure> {
    let value = value.trim();
    check_len(field, value, MAX_WORD_CHARS)?;
    Ok(value)
}

/// What the alert watches: `("card" | "product", external id)` from exactly one of the two
/// id arguments.
fn target<'a>(
    card_id: Option<&'a str>,
    product_id: Option<&'a str>,
) -> Result<(&'static str, &'a str), ToolFailure> {
    let (kind, field, id) = match (trimmed(card_id), trimmed(product_id)) {
        (Some(id), None) => ("card", "card_id", id),
        (None, Some(id)) => ("product", "product_id", id),
        _ => {
            return Err(ToolFailure::new(
                "give exactly one of card_id (from search_cards) or product_id (from \
                 search_products)",
            ));
        }
    };
    check_len(field, id, MAX_ID_CHARS)?;
    Ok((kind, id))
}

/// Load the caller's alert for `game`: someone else's, another game's and an unknown id are
/// all the one `"alert not found"`.
async fn load_own_alert(
    state: &AppState,
    user_id: i32,
    game: &str,
    alert_id: i64,
) -> Result<crate::entities::price_alert::Model, ToolFailure> {
    let id = resolve_alert_id(alert_id)?;
    let alert = load_alert(state, user_id, id).await?;
    if alert.game != game {
        return Err(AppError::NotFound("alert not found".to_string()).into());
    }
    Ok(alert)
}

pub async fn create(
    ctx: &ToolContext<'_>,
    input: CreatePriceAlertInput,
) -> Result<CreatePriceAlertOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let (kind, external_id) = target(input.card_id.as_deref(), input.product_id.as_deref())?;
    let finish = word(
        "finish",
        trimmed(input.finish.as_deref()).unwrap_or("nonfoil"),
    )?;
    let direction = word("direction", &input.direction)?;
    let request = CreateAlertRequest {
        game,
        target_kind: kind.to_string(),
        external_id: external_id.to_string(),
        finish: finish.to_string(),
        direction: direction.to_string(),
        threshold: input.threshold_usd.to_threshold(),
    };
    let created = create_alert_for(ctx.state, ctx.principal.user.id, &request).await?;
    Ok(CreatePriceAlertOutput {
        alert: AlertSummary::of(ctx, created),
        delivery: Delivery::read(ctx).await?,
    })
}

pub async fn update(
    ctx: &ToolContext<'_>,
    input: UpdatePriceAlertInput,
) -> Result<UpdatePriceAlertOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let finish = trimmed(input.finish.as_deref())
        .map(|f| word("finish", f))
        .transpose()?;
    let direction = trimmed(input.direction.as_deref())
        .map(|d| word("direction", d))
        .transpose()?;
    let threshold = input.threshold_usd.as_ref().map(UsdAmount::to_threshold);
    if finish.is_none() && direction.is_none() && threshold.is_none() && input.enabled.is_none() {
        return Err(ToolFailure::new(
            "nothing to change: give at least one of threshold_usd, direction, finish or \
             enabled",
        ));
    }
    let alert = load_own_alert(ctx.state, ctx.principal.user.id, &game, input.alert_id).await?;
    let previous = AlertSettings {
        finish: alert.finish.clone(),
        direction: alert.direction.clone(),
        threshold_usd: alert.threshold.clone(),
        enabled: alert.is_active,
    };
    let rearmed = finish.is_some() || direction.is_some() || threshold.is_some();
    let request = UpdateAlertRequest {
        finish: finish.map(str::to_string),
        direction: direction.map(str::to_string),
        threshold,
        is_active: input.enabled,
    };
    let updated = update_alert_for(ctx.state, alert, &request).await?;
    Ok(UpdatePriceAlertOutput {
        alert: AlertSummary::of(ctx, updated),
        previous,
        rearmed,
    })
}

pub async fn delete(
    ctx: &ToolContext<'_>,
    input: DeletePriceAlertInput,
) -> Result<DeletePriceAlertOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let alert = load_own_alert(ctx.state, ctx.principal.user.id, &game, input.alert_id).await?;
    // Dressed before the delete, for the answer.
    let mut dressed = build_alert_responses(ctx.state, vec![alert.clone()]).await?;
    let deleted = AlertSummary::of(ctx, dressed.remove(0));
    delete_alert_for(ctx.state, alert).await?;
    Ok(DeletePriceAlertOutput { deleted })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_target_is_exactly_one_id() {
        assert_eq!(target(Some(" abc "), None).ok(), Some(("card", "abc")));
        assert_eq!(
            target(None, Some("900001")).ok(),
            Some(("product", "900001"))
        );
        // Blank counts as absent.
        assert_eq!(
            target(Some("  "), Some("900001")).ok(),
            Some(("product", "900001"))
        );
        for (card, product) in [(None, None), (Some("a"), Some("b")), (Some(" "), None)] {
            let failure = target(card, product).expect_err("not exactly one");
            assert!(failure.0.contains("exactly one"), "{card:?} {product:?}");
        }
        let long = "x".repeat(MAX_ID_CHARS + 1);
        assert!(target(Some(&long), None).is_err());
    }

    #[test]
    fn a_word_argument_is_trimmed_and_bounded() {
        assert_eq!(word("finish", " foil ").ok(), Some("foil"));
        assert!(word("finish", &"f".repeat(MAX_WORD_CHARS + 1)).is_err());
    }

    #[test]
    fn the_writes_state_their_limits_and_end_with_the_confirmation() {
        let create = create_tool();
        let text = create.description.as_deref().unwrap_or_default();
        assert!(text.contains("at most 500 alerts"), "{text}");
        assert!(text.contains("at most 1000000"), "{text}");
        assert!(text.contains("USD only"), "{text}");
        assert!(text.contains("Not idempotent"), "{text}");
        assert!(text.contains("settings_url"), "{text}");
        for tool in [create_tool(), update_tool(), delete_tool()] {
            let text = tool.description.as_deref().unwrap_or_default();
            assert!(text.ends_with(ALERT_CONFIRMATION), "{}", tool.name);
        }
        assert!(
            delete_tool()
                .description
                .as_deref()
                .unwrap_or_default()
                .contains("cannot be undone")
        );
        assert!(
            update_tool()
                .description
                .as_deref()
                .unwrap_or_default()
                .contains("re-arms")
        );
    }
}
