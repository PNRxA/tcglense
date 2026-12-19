use sea_orm::entity::prelude::*;

/// SeaORM entity for the `alert_channels` table (issue #525): a user's price-alert
/// **notification delivery settings**, one row per user (a unique `user_id`).
///
/// The two free channels are fully self-service and need no operator/global config: a
/// Discord **incoming webhook URL**, and a Telegram **bot token + chat id** (the user
/// makes a bot with @BotFather and reads their chat id). Email is opt-in per user
/// (`email_enabled`) and only ever delivered when the deployment also turns it on
/// (`ALERTS_EMAIL_ENABLED`) and has a real email provider configured.
///
/// The webhook URL and bot token are **credentials** — they're redacted in the manual
/// `Debug` below so a `{:?}` / log line can never leak them (mirroring how `Config` and
/// `Emailer` redact their keys). They must stay reversible (unlike a password), so they
/// are stored as-is rather than hashed. The row is created on first save (upsert per user).
#[derive(Clone, DeriveEntityModel)]
#[sea_orm(table_name = "alert_channels")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,
    /// Owning user (`users.id`, unique). Deleting the user cascades the row away.
    pub user_id: i32,
    /// Discord incoming-webhook URL (`https://discord.com/api/webhooks/…`), or null.
    /// Host-allow-listed on save and again before every send (SSRF defence).
    pub discord_webhook_url: Option<String>,
    /// Whether the Discord channel delivers (lets a user pause it without clearing the URL).
    /// Delivery needs this **and** a non-null `discord_webhook_url`.
    pub discord_enabled: bool,
    /// Telegram bot token (from @BotFather), or null. Paired with `telegram_chat_id`.
    pub telegram_bot_token: Option<String>,
    /// Telegram chat id to deliver to, or null. Paired with `telegram_bot_token`.
    pub telegram_chat_id: Option<String>,
    /// Whether the Telegram channel delivers (pause without clearing the token/chat id).
    /// Delivery needs this **and** both `telegram_bot_token` + `telegram_chat_id`.
    pub telegram_enabled: bool,
    /// Whether the user opted into email alerts (delivered to their account email).
    /// Effective only when the deployment enables `ALERTS_EMAIL_ENABLED` too.
    pub email_enabled: bool,
    /// Whether the user opted into a heads-up the day before a **Secret Lair release** — a
    /// drop inside `sld`, or a set that is itself a Secret Lair release (The Zeta Set, `slz`).
    /// Off by default (a deliberate opt-in). Delivered over the same channels above by
    /// [`crate::release_alerts`].
    pub sld_release_enabled: bool,
    /// Whether the user opted into a heads-up the day before a **new regular set** releases
    /// (one notification per set/theme, not per product; a Secret Lair-coded set counts as a
    /// set here too, worded as one unless the flag above is also on). Off by default.
    pub set_release_enabled: bool,
    /// Whether the user opted into **big-move alerts** — a digest when a card they hold moves
    /// by at least [`Self::collection_move_percent`] over [`Self::collection_move_window_days`]
    /// ([`crate::move_alerts`]). Off by default (a deliberate opt-in, like the release flags).
    pub collection_move_enabled: bool,
    /// The big-move threshold, in whole percent (5..=1000). Default 25.
    pub collection_move_percent: i32,
    /// The big-move window in days: exactly 1, 7 or 30. Default 7.
    pub collection_move_window_days: i32,
    /// The big-move price floor, a normalised USD decimal string: a move counts only when the
    /// higher of its two prices is at least this. Default `"1.00"`.
    pub collection_move_min_price: String,
    /// Which way a big move must go: `"up"` (default), `"down"` or `"both"`.
    pub collection_move_direction: String,
    pub created_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
}

// Manual `Debug` so the Discord webhook URL and Telegram bot token — both credentials —
// can never leak via `{:?}` / a tracing field, matching the redaction `Config` and
// `Emailer` apply to their own secrets.
impl std::fmt::Debug for Model {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("alert_channel::Model")
            .field("id", &self.id)
            .field("user_id", &self.user_id)
            .field(
                "discord_webhook_url",
                &self.discord_webhook_url.as_ref().map(|_| "[redacted]"),
            )
            .field("discord_enabled", &self.discord_enabled)
            .field(
                "telegram_bot_token",
                &self.telegram_bot_token.as_ref().map(|_| "[redacted]"),
            )
            // The chat id is a destination, not a secret, but keep it terse.
            .field("telegram_chat_id", &self.telegram_chat_id)
            .field("telegram_enabled", &self.telegram_enabled)
            .field("email_enabled", &self.email_enabled)
            .field("sld_release_enabled", &self.sld_release_enabled)
            .field("set_release_enabled", &self.set_release_enabled)
            .field("collection_move_enabled", &self.collection_move_enabled)
            .field("collection_move_percent", &self.collection_move_percent)
            .field(
                "collection_move_window_days",
                &self.collection_move_window_days,
            )
            .field("collection_move_min_price", &self.collection_move_min_price)
            .field("collection_move_direction", &self.collection_move_direction)
            .field("created_at", &self.created_at)
            .field("updated_at", &self.updated_at)
            .finish()
    }
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
