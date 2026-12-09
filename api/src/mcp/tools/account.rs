//! `get_account`: who the connected user is, as far as an assistant needs — their username
//! and public handle (`null` until chosen) and the display currency the TCGLense app shows
//! prices in, with the one exchange rate that turns the USD every tool returns into it.
//!
//! The REST twins are `GET /api/auth/me` (the account; its in-process "core" is the user row
//! the credential already resolved, [`crate::auth::username::handle_of`] for the handle) and
//! `GET /api/currencies` (the cached daily reference rates, [`crate::currency::CurrencyRates`]).
//! Deliberately narrower than `/me`: never the email address, the id, the accent or anything
//! about credentials, and account settings stay unwritable through MCP.
//!
//! Only the user's own rate is returned, not the whole table: the tool answers "how does this
//! user see prices", and a USD user then needs no rate feed at all (no outbound fetch, no
//! failure mode). A rate the feed cannot supply right now is `null` with a note to quote USD
//! — the app's own fallback (`formatConvertedUsd` in `web/src/lib/currency.ts`) — never an
//! error: the account half still answers.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::auth::username::handle_of;
use crate::currency::{CurrencyRatesResponse, DEFAULT_CURRENCY};
use crate::entities::user;

use super::{ToolContext, ToolFailure, input_schema, read_only, resolve_game};

pub const NAME: &str = "get_account";

/// The account is the connected user's, the same in every game; `game` is taken (and
/// validated) only so every tool reads the same way.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct GetAccountInput {
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game. The
    /// account and its display currency are the same in every game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct GetAccountOutput {
    /// The username the user chose, or `null` until they choose one (in the TCGLense app's
    /// account settings).
    pub username: Option<String>,
    /// Their public handle (username + number, e.g. "alice-0001") — what another player's
    /// `handle` argument names — or `null` without a username.
    pub handle: Option<String>,
    /// The currency the TCGLense app shows prices in for this user (ISO code, e.g. "EUR").
    pub currency: String,
    /// Units of `currency` per 1 USD: multiply a `*_usd` price by it. 1 for USD; `null` when
    /// the rate is unavailable right now.
    pub usd_rate: Option<f64>,
    /// The date of that reference rate ("YYYY-MM-DD"), or `null` for USD or no rate.
    pub rate_as_of: Option<String>,
    /// How to quote prices with it.
    pub note: &'static str,
}

const NOTE_USD: &str = "Prices from every TCGLense tool are in USD (`usd`, `usd_foil`, `usd_etched` and `*_usd` fields; get_card's `eur` is already \
     euros and `tix` Magic Online tickets — never convert those), which is also this user's \
     display currency: quote them as returned.";
const NOTE_CONVERT: &str = "Prices from every TCGLense tool are in USD (`usd`, `usd_foil`, `usd_etched` and `*_usd` fields; get_card's `eur` is already \
     euros and `tix` Magic Online tickets — never convert those). To \
     quote one the way the TCGLense app shows it, multiply it by `usd_rate` and show it in \
     `currency`; say it is converted from USD at that day's reference rate when precision \
     matters. Thresholds such as price alerts stay in USD.";
const NOTE_NO_RATE: &str = "Prices from every TCGLense tool are in USD (`usd`, `usd_foil`, `usd_etched` and `*_usd` fields; get_card's `eur` is already \
     euros and `tix` Magic Online tickets — never convert those). The \
     exchange rate to this user's display currency is unavailable right now, so quote prices \
     in USD and say so (the TCGLense app falls back to USD the same way).";

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        "Read who the connected user is: their username and public handle (null until they \
         choose a username) and their display currency — the currency the TCGLense app shows \
         prices in — with `usd_rate`, the reference exchange rate from USD, and its date. \
         The prices these tools return are in USD — multiply by `usd_rate` to quote one in \
         the user's currency — except get_card's `eur` (already euros) and `tix` (Magic Online \
         tickets), which are never converted. Read-only: account settings (username, currency, email, password) \
         cannot be changed here — the user changes them in the TCGLense app.",
        input_schema::<GetAccountInput>(),
    )
    .with_title("Get account")
    .with_annotations(read_only("Get account"))
}

/// The answer for `user`, given the rate snapshot (`None`: the feed is unavailable, or not
/// needed because the user's currency is USD).
fn account_view(user: &user::Model, rates: Option<&CurrencyRatesResponse>) -> GetAccountOutput {
    let currency = user.currency.clone();
    let (usd_rate, rate_as_of, note) = if currency == DEFAULT_CURRENCY {
        (Some(1.0), None, NOTE_USD)
    } else {
        match rates.and_then(|rates| Some((rates.rates.get(&currency)?, &rates.as_of))) {
            Some((rate, as_of)) => (Some(*rate), Some(as_of.clone()), NOTE_CONVERT),
            None => (None, None, NOTE_NO_RATE),
        }
    };
    GetAccountOutput {
        username: user.username.clone(),
        handle: handle_of(user),
        currency,
        usd_rate,
        rate_as_of,
        note,
    }
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: GetAccountInput,
) -> Result<GetAccountOutput, ToolFailure> {
    resolve_game(input.game.as_deref())?;
    let user = &ctx.principal.user;
    let rates = if user.currency == DEFAULT_CURRENCY {
        None
    } else {
        // The SPA's own feed (single-flight, bounded-stale cache). Unavailable is not a
        // failure of this tool: the user's account still answers, with a USD fallback.
        match ctx.state.currency_rates.latest(&ctx.state.http).await {
            Ok(rates) => Some(rates),
            Err(err) => {
                tracing::warn!(error = %err, "get_account: currency rates unavailable");
                None
            }
        }
    };
    Ok(account_view(user, rates.as_ref()))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn user(currency: &str, username: Option<&str>, discriminator: Option<i32>) -> user::Model {
        let now = chrono::Utc::now();
        user::Model {
            id: 7,
            email: "someone@example.com".into(),
            password_hash: Some("x".into()),
            created_at: now,
            updated_at: now,
            session_version: 0,
            email_verified_at: Some(now),
            username: username.map(str::to_string),
            discriminator,
            currency: currency.into(),
            accent: "pink".into(),
        }
    }

    fn rates() -> CurrencyRatesResponse {
        CurrencyRatesResponse {
            base: "USD".into(),
            as_of: "2026-12-08".into(),
            rates: BTreeMap::from([("USD".into(), 1.0), ("EUR".into(), 0.9)]),
        }
    }

    #[test]
    fn a_new_user_has_no_handle_and_reads_usd_with_no_rate_feed() {
        let view = account_view(&user("USD", None, None), None);
        assert_eq!(view.username, None);
        assert_eq!(view.handle, None);
        assert_eq!(view.currency, "USD");
        assert_eq!(view.usd_rate, Some(1.0));
        assert_eq!(view.rate_as_of, None);
        assert_eq!(view.note, NOTE_USD);
    }

    #[test]
    fn a_chosen_username_reads_with_its_handle_and_a_converted_currency() {
        let view = account_view(&user("EUR", Some("alice"), Some(1)), Some(&rates()));
        assert_eq!(view.username.as_deref(), Some("alice"));
        assert_eq!(view.handle.as_deref(), Some("alice-0001"));
        assert_eq!(view.currency, "EUR");
        assert_eq!(view.usd_rate, Some(0.9));
        assert_eq!(view.rate_as_of.as_deref(), Some("2026-12-08"));
        assert_eq!(view.note, NOTE_CONVERT);
    }

    #[test]
    fn an_unavailable_rate_falls_back_to_usd_rather_than_failing() {
        for rates in [None, Some(rates())] {
            // GBP is missing from the fixture table, as an unavailable feed is.
            let view = account_view(&user("GBP", None, None), rates.as_ref());
            assert_eq!(view.currency, "GBP");
            assert_eq!(view.usd_rate, None);
            assert_eq!(view.rate_as_of, None);
            assert_eq!(view.note, NOTE_NO_RATE);
        }
    }

    #[test]
    fn the_output_never_carries_the_email_or_the_account_id() {
        let view = account_view(&user("EUR", Some("alice"), Some(1)), Some(&rates()));
        let json = serde_json::to_value(&view).expect("serializes");
        let mut keys: Vec<&str> = json
            .as_object()
            .expect("object")
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "currency",
                "handle",
                "note",
                "rate_as_of",
                "usd_rate",
                "username"
            ]
        );
        assert!(!json.to_string().contains("someone@example.com"));
    }

    #[test]
    fn the_description_says_settings_stay_unwritable() {
        let description = tool().description.unwrap_or_default().to_string();
        assert!(description.contains("cannot be changed here"));
        assert!(description.contains("USD"));
        assert!(description.contains("usd_rate"));
    }
}
