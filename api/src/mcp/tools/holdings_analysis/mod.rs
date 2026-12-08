//! `get_holdings_analysis`: one of the collection / wish-list landing's summary or analytics
//! reads per call, through the REST handlers' own cores —
//!
//! - `summary`: `collection::summary` / `wishlist::summary` over `resolve_set_scope`
//!   (`GET …/summary`, and `/api/u/{handle}[/wishlist]/{game}/summary`);
//! - `sets`: `collection::owned_sets` / `wishlist::wanted_sets` (`GET …/sets`, and the
//!   public mirrors);
//! - `breakdown`: `collection::breakdown_body` / `wishlist::breakdown_body`;
//! - `value_history`, `value_change`, `movers` (collection only):
//!   `collection::{value_history_body, value_change_body, movers_body}`.
//!
//! The four `*_body` cores answer through the analytics response cache (each under its
//! surface's holdings version, as on REST), and their REST routes are the per-user
//! **Analytics** rate class; `/api/mcp` is one path in the General bucket, so those kinds
//! charge the class here ([`rate::HOLDINGS_ANALYSIS`]) — after the argument-shape checks,
//! before any read — while `summary` and `sets`, General on REST too, charge nothing extra.
//!
//! `handle` reads another user's public list for the two kinds the public API mirrors
//! (`summary`, `sets`), through the public routes' visibility gate
//! ([`super::holdings_list::public_owner`]).
//!
//! The answer is one envelope, `{ list, kind, handle, <kind>: {...} }`; the compact,
//! bounded projections are in [`project`].

mod project;

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::collection::{MoversParams, ValueChangeParams};
use crate::handlers::shared::breakdown::BreakdownParams;
use crate::handlers::shared::{PriceParams, resolve_set_scope};
use crate::handlers::{collection, wishlist};

use super::adjust::HoldingList;
use super::holdings_list::{MAX_HANDLE_CHARS, MAX_SET_CHARS, handle_arg, public_owner};
use super::{
    ToolContext, ToolFailure, check_len, input_schema, rate, read_only, resolve_game, trimmed,
};

use project::{MAX_HISTORY_POINTS, SETS_PER_PAGE};

pub const NAME: &str = "get_holdings_analysis";
/// Highest `page` a `sets` call accepts.
pub const MAX_PAGE: u32 = 1_000;

/// Which read `get_holdings_analysis` runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars", inline)]
#[serde(rename_all = "snake_case")]
pub enum HoldingsAnalysisKind {
    /// Distinct cards, copies and value of the whole list (or one set).
    Summary,
    /// Per-set completion and value, newest set first.
    Sets,
    /// Value and copies by rarity, colour, card type and finish; the top holdings.
    Breakdown,
    /// The collection's value over time (collection only).
    ValueHistory,
    /// How much the collection's value moved over a window (collection only).
    ValueChange,
    /// The held cards and sealed products whose price moved most (collection only).
    Movers,
}

impl HoldingsAnalysisKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Summary => "summary",
            Self::Sets => "sets",
            Self::Breakdown => "breakdown",
            Self::ValueHistory => "value_history",
            Self::ValueChange => "value_change",
            Self::Movers => "movers",
        }
    }

    /// Whether the REST route is the Analytics rate class (charged in-tool).
    fn is_analytics(self) -> bool {
        matches!(
            self,
            Self::Breakdown | Self::ValueHistory | Self::ValueChange | Self::Movers
        )
    }

    /// Whether the read exists for the collection only (price-history analytics).
    fn collection_only(self) -> bool {
        matches!(self, Self::ValueHistory | Self::ValueChange | Self::Movers)
    }

    /// Whether a public profile mirrors it (so `handle` is allowed).
    fn public(self) -> bool {
        matches!(self, Self::Summary | Self::Sets)
    }
}

/// A `value_history` window, as the REST `range` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars", inline)]
pub enum HistoryRange {
    /// The last 7 days, daily.
    #[serde(rename = "7d")]
    Week,
    /// The last 30 days, daily (the default).
    #[serde(rename = "30d")]
    Month,
    /// The last year, weekly.
    #[serde(rename = "1y")]
    Year,
    /// The last 2 years, fortnightly.
    #[serde(rename = "2y")]
    TwoYears,
    /// The last 3 years, monthly.
    #[serde(rename = "3y")]
    ThreeYears,
    /// All of the history, about every two months.
    #[serde(rename = "all")]
    All,
}

impl HistoryRange {
    fn token(self) -> &'static str {
        match self {
            Self::Week => "7d",
            Self::Month => "30d",
            Self::Year => "1y",
            Self::TwoYears => "2y",
            Self::ThreeYears => "3y",
            Self::All => "all",
        }
    }
}

/// A `value_change` / `movers` window, as the REST `window` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars", inline)]
#[serde(rename_all = "snake_case")]
pub enum MoveWindow {
    Day,
    /// The default.
    Week,
    Month,
    Year,
    TwoYear,
    ThreeYear,
    AllTime,
}

impl MoveWindow {
    fn token(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
            Self::Year => "year",
            Self::TwoYear => "two_year",
            Self::ThreeYear => "three_year",
            Self::AllTime => "all_time",
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct GetHoldingsAnalysisInput {
    /// Which read to run.
    pub kind: HoldingsAnalysisKind,
    /// Which list: "collection" (default) or "wishlist" (not for value_history,
    /// value_change or movers).
    #[serde(default)]
    #[schemars(with = "HoldingList")]
    pub list: Option<HoldingList>,
    /// kinds "summary" and "sets" only: another user's public handle (e.g. "alice-0001")
    /// to read their *public* list instead of the user's own.
    #[schemars(length(max = MAX_HANDLE_CHARS))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub handle: Option<String>,
    /// kind "summary" only: scope the figures to one set code, e.g. "dsk".
    #[schemars(length(max = MAX_SET_CHARS))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub set: Option<String>,
    /// kind "sets" only: which page of 50 sets (1-based, default 1).
    #[schemars(range(min = 1, max = MAX_PAGE))]
    #[serde(default)]
    #[schemars(with = "u32")]
    pub page: Option<u32>,
    /// kind "value_history" only: the window and resolution (default "30d").
    #[serde(default)]
    #[schemars(with = "HistoryRange")]
    pub range: Option<HistoryRange>,
    /// kinds "value_change" and "movers" only: the window (default "week").
    #[serde(default)]
    #[schemars(with = "MoveWindow")]
    pub window: Option<MoveWindow>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

/// The tool's answer: the list, the kind, whose list, and the kind's result under its key.
#[derive(Debug, Serialize)]
pub struct GetHoldingsAnalysisOutput {
    pub list: HoldingList,
    pub kind: HoldingsAnalysisKind,
    /// The public handle read, or `null` for the user's own list.
    pub handle: Option<String>,
    #[serde(flatten)]
    pub result: AnalysisResult,
}

/// One result per kind, serialised under the kind's name (`"summary": {...}`).
#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AnalysisResult {
    Summary(project::SummaryOut),
    Sets(project::SetsOut),
    Breakdown(project::BreakdownOut),
    ValueHistory(project::HistoryOut),
    ValueChange(project::ValueChangeOut),
    Movers(project::MoversOut),
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        format!(
            "Summaries and analytics of the user's collection (default) or wish list (cards \
             only — sealed products are in list_product_holdings); `kind` picks one read. \
             \"summary\": distinct cards, copies, total value and its bulk part (copies under \
             $1 each), optionally for one `set`. \"sets\": each set the list holds cards in, \
             newest first, {SETS_PER_PAGE} a page (`page`; exact `total_sets`, `has_more`): cards held of \
             the set's total (the app's N/M completion), copies and value. \"breakdown\": \
             copies and value by rarity, colour identity, card type and finish, plus the ten \
             most valuable holdings by held value (price × copies). Collection only: \
             \"value_history\": the current collection re-priced on past days (holdings are \
             not dated, so early days under-count a basket whose cards were priced later), \
             cards and sealed products as separate values, oldest first, at the `range`'s \
             resolution (7d and 30d daily, 1y weekly, 2y fortnightly, 3y monthly, all about \
             every two months; default 30d), at most {MAX_HISTORY_POINTS} points, the newest \
             kept (`truncated` says so). \"value_change\": the value at the latest price \
             capture and how much it moved over the `window` (default week), for cards, sealed \
             and both; a change is `null` when the history is shorter than the window. \
             \"movers\": the five biggest gainers and losers over the `window` among held \
             cards and, separately, held sealed products — each the price change of ONE copy, \
             never multiplied by the copies held. `null` means unknown or unpriced, never \
             zero. With `handle`, kinds \"summary\" and \"sets\" read another user's public \
             list (an unknown handle and a list that is not public are the same not-found). \
             Kinds breakdown, value_history, value_change and movers only: {}",
            rate::HOLDINGS_ANALYSIS.sentence()
        ),
        input_schema::<GetHoldingsAnalysisInput>(),
    )
    .with_title("Analyse holdings")
    .with_annotations(read_only("Analyse holdings"))
}

/// The kind-specific inputs, validated against the kind (an input for another kind is
/// refused rather than ignored), plus the list and handle rules.
#[derive(Debug, Default, PartialEq)]
struct KindInputs {
    handle: Option<String>,
    set: Option<String>,
    page: u32,
    range: Option<HistoryRange>,
    window: Option<MoveWindow>,
}

fn kind_inputs(input: &GetHoldingsAnalysisInput) -> Result<KindInputs, ToolFailure> {
    use HoldingsAnalysisKind as K;
    let kind = input.kind;
    let list = input.list.unwrap_or_default();
    let refuse = |what: &str, kinds: &str| {
        Err(ToolFailure::new(format!(
            "{what} applies only to {kinds}, not \"{}\"",
            kind.as_str()
        )))
    };
    if kind.collection_only() && matches!(list, HoldingList::Wishlist) {
        return Err(ToolFailure::new(format!(
            "kind \"{}\" reads the collection only: the wish list has no value or price \
             analytics (use kind \"summary\" or \"breakdown\" for what it would cost)",
            kind.as_str()
        )));
    }
    let handle = handle_arg(input.handle.as_deref())?;
    if handle.is_some() && !kind.public() {
        return refuse(
            "`handle`",
            "kinds \"summary\" and \"sets\" (what a public profile shares)",
        );
    }
    let set = trimmed(input.set.as_deref());
    if set.is_some() && kind != K::Summary {
        return refuse("`set`", "kind \"summary\"");
    }
    if let Some(set) = set {
        check_len("set", set, MAX_SET_CHARS)?;
    }
    if input.page.is_some() && kind != K::Sets {
        return refuse("`page`", "kind \"sets\"");
    }
    let page = input.page.unwrap_or(1);
    if !(1..=MAX_PAGE).contains(&page) {
        return Err(ToolFailure::new(format!(
            "page must be between 1 and {MAX_PAGE}"
        )));
    }
    if input.range.is_some() && kind != K::ValueHistory {
        return refuse("`range`", "kind \"value_history\"");
    }
    if input.window.is_some() && !matches!(kind, K::ValueChange | K::Movers) {
        return refuse("`window`", "kinds \"value_change\" and \"movers\"");
    }
    Ok(KindInputs {
        handle,
        // Set codes are stored lower-case (the catalog search folds them the same way).
        set: set.map(str::to_lowercase),
        page,
        range: input.range,
        window: input.window,
    })
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: GetHoldingsAnalysisInput,
) -> Result<GetHoldingsAnalysisOutput, ToolFailure> {
    // The argument-shape checks first: they read nothing, and a malformed call is the
    // caller's to fix whatever its budget.
    let game = resolve_game(input.game.as_deref())?;
    let list = input.list.unwrap_or_default();
    let kind = input.kind;
    let inputs = kind_inputs(&input)?;

    // Then the Analytics unit for the kinds whose REST route is in that class, before any
    // read: REST charges every request to those paths.
    if kind.is_analytics() {
        rate::HOLDINGS_ANALYSIS.charge(ctx, NAME).await?;
    }

    let state = ctx.state;
    let user = &ctx.principal.user;
    let user_id = match &inputs.handle {
        Some(handle) => public_owner(ctx, list, handle, &game).await?,
        None => user.id,
    };
    // The bulk cutoff is the app's default ($1): every read below takes the REST default.
    let bulk = BreakdownParams::default().bulk_threshold_cents();

    let result = match kind {
        HoldingsAnalysisKind::Summary => {
            let set_codes = resolve_set_scope(state, &game, inputs.set.as_deref(), false).await?;
            let scope = set_codes.as_deref();
            let summary = match list {
                HoldingList::Collection => {
                    collection::summary(&state.db, user_id, &game, scope, bulk).await?
                }
                HoldingList::Wishlist => {
                    wishlist::summary(&state.db, user_id, &game, scope, bulk).await?
                }
            };
            AnalysisResult::Summary(project::summary(inputs.set, summary))
        }
        HoldingsAnalysisKind::Sets => {
            let sets = match list {
                HoldingList::Collection => {
                    collection::owned_sets(state, user_id, &game, bulk).await?
                }
                HoldingList::Wishlist => wishlist::wanted_sets(state, user_id, &game, bulk).await?,
            };
            AnalysisResult::Sets(project::sets(
                ctx.links,
                &game,
                sets.data,
                u64::from(inputs.page),
            ))
        }
        HoldingsAnalysisKind::Breakdown => {
            let params = BreakdownParams::default();
            let body = match list {
                HoldingList::Collection => {
                    collection::breakdown_body(state, user_id, &game, &params).await?
                }
                HoldingList::Wishlist => {
                    wishlist::breakdown_body(state, user_id, &game, &params).await?
                }
            };
            AnalysisResult::Breakdown(project::breakdown(&body)?)
        }
        HoldingsAnalysisKind::ValueHistory => {
            let range = inputs.range.unwrap_or(HistoryRange::Month).token();
            let params = PriceParams {
                range: Some(range.to_string()),
            };
            let body = collection::value_history_body(state, user, &game, &params).await?;
            AnalysisResult::ValueHistory(project::history(&body, range)?)
        }
        HoldingsAnalysisKind::ValueChange => {
            let window = inputs.window.unwrap_or(MoveWindow::Week).token();
            let params = ValueChangeParams {
                window: Some(window.to_string()),
            };
            let body = collection::value_change_body(state, user, &game, &params).await?;
            AnalysisResult::ValueChange(project::value_change(&body)?)
        }
        HoldingsAnalysisKind::Movers => {
            let window = inputs.window.unwrap_or(MoveWindow::Week).token();
            let params = MoversParams {
                window: Some(window.to_string()),
            };
            let body = collection::movers_body(state, user, &game, &params).await?;
            AnalysisResult::Movers(project::movers(&body, window, ctx.links, &game)?)
        }
    };
    Ok(GetHoldingsAnalysisOutput {
        list,
        kind,
        handle: inputs.handle,
        result,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(kind: HoldingsAnalysisKind) -> GetHoldingsAnalysisInput {
        GetHoldingsAnalysisInput {
            kind,
            list: None,
            handle: None,
            set: None,
            page: None,
            range: None,
            window: None,
            game: None,
        }
    }

    #[test]
    fn kind_inputs_belong_to_their_kind() {
        use HoldingsAnalysisKind as K;
        let summary = GetHoldingsAnalysisInput {
            set: Some(" DSK ".into()),
            handle: Some(" alice-0001 ".into()),
            ..input(K::Summary)
        };
        let inputs = kind_inputs(&summary).expect("valid");
        assert_eq!(inputs.set.as_deref(), Some("dsk"));
        assert_eq!(inputs.handle.as_deref(), Some("alice-0001"));
        assert_eq!(inputs.page, 1);

        let cases = [
            (
                GetHoldingsAnalysisInput {
                    set: Some("dsk".into()),
                    ..input(K::Sets)
                },
                "`set`",
            ),
            (
                GetHoldingsAnalysisInput {
                    page: Some(2),
                    ..input(K::Summary)
                },
                "`page`",
            ),
            (
                GetHoldingsAnalysisInput {
                    range: Some(HistoryRange::Year),
                    ..input(K::Movers)
                },
                "`range`",
            ),
            (
                GetHoldingsAnalysisInput {
                    window: Some(MoveWindow::Day),
                    ..input(K::ValueHistory)
                },
                "`window`",
            ),
            (
                GetHoldingsAnalysisInput {
                    handle: Some("alice-0001".into()),
                    ..input(K::Breakdown)
                },
                "`handle`",
            ),
        ];
        for (call, field) in cases {
            let failure = kind_inputs(&call).expect_err(field);
            assert!(failure.0.starts_with(field), "{}", failure.0);
        }
        // A blank handle or set counts as absent, like every optional string.
        let blank = GetHoldingsAnalysisInput {
            handle: Some("  ".into()),
            set: Some(" ".into()),
            ..input(K::Movers)
        };
        assert_eq!(
            kind_inputs(&blank).expect("valid"),
            KindInputs {
                page: 1,
                ..KindInputs::default()
            }
        );
    }

    #[test]
    fn the_wish_list_has_no_price_analytics() {
        use HoldingsAnalysisKind as K;
        for kind in [K::ValueHistory, K::ValueChange, K::Movers] {
            let call = GetHoldingsAnalysisInput {
                list: Some(HoldingList::Wishlist),
                ..input(kind)
            };
            let failure = kind_inputs(&call).expect_err("collection only");
            assert!(failure.0.contains("collection only"), "{}", failure.0);
        }
        for kind in [K::Summary, K::Sets, K::Breakdown] {
            let call = GetHoldingsAnalysisInput {
                list: Some(HoldingList::Wishlist),
                ..input(kind)
            };
            assert!(kind_inputs(&call).is_ok(), "{kind:?}");
        }
    }

    #[test]
    fn caps_are_checked() {
        use HoldingsAnalysisKind as K;
        for page in [0, MAX_PAGE + 1] {
            let call = GetHoldingsAnalysisInput {
                page: Some(page),
                ..input(K::Sets)
            };
            assert!(kind_inputs(&call).is_err(), "{page}");
        }
        let call = GetHoldingsAnalysisInput {
            set: Some("s".repeat(MAX_SET_CHARS + 1)),
            ..input(K::Summary)
        };
        assert!(kind_inputs(&call).is_err());
        let call = GetHoldingsAnalysisInput {
            handle: Some("h".repeat(MAX_HANDLE_CHARS + 1)),
            ..input(K::Sets)
        };
        assert!(kind_inputs(&call).is_err());
    }

    #[test]
    fn the_tokens_are_the_rest_routes_own() {
        for range in [
            HistoryRange::Week,
            HistoryRange::Month,
            HistoryRange::Year,
            HistoryRange::TwoYears,
            HistoryRange::ThreeYears,
            HistoryRange::All,
        ] {
            assert!(
                crate::handlers::shared::PriceRange::parse(range.token()).is_ok(),
                "{range:?}"
            );
            let parsed: HistoryRange =
                serde_json::from_value(serde_json::json!(range.token())).expect("round trip");
            assert_eq!(parsed, range);
        }
        for window in [
            MoveWindow::Day,
            MoveWindow::Week,
            MoveWindow::Month,
            MoveWindow::Year,
            MoveWindow::TwoYear,
            MoveWindow::ThreeYear,
            MoveWindow::AllTime,
        ] {
            let parsed: MoveWindow =
                serde_json::from_value(serde_json::json!(window.token())).expect("round trip");
            assert_eq!(parsed, window);
        }
    }

    #[test]
    fn only_the_rest_analytics_kinds_are_charged() {
        use HoldingsAnalysisKind as K;
        let charged: Vec<_> = [
            K::Summary,
            K::Sets,
            K::Breakdown,
            K::ValueHistory,
            K::ValueChange,
            K::Movers,
        ]
        .into_iter()
        .filter(|k| k.is_analytics())
        .collect();
        assert_eq!(
            charged,
            [K::Breakdown, K::ValueHistory, K::ValueChange, K::Movers]
        );
    }

    #[test]
    fn the_description_states_the_caveats_and_the_rate_limit() {
        let tool = tool();
        let description = tool.description.as_deref().unwrap_or_default();
        for phrase in [
            "ONE copy",
            "never multiplied",
            "under-count",
            "at most 60 points",
            "50 a page",
            "same not-found",
            "30 calls a minute",
            "never zero",
        ] {
            assert!(description.contains(phrase), "{phrase}");
        }
    }
}
