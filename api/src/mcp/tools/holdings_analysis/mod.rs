//! `get_holdings_analysis`: one of the collection / wish-list landing's summary or analytics
//! reads per call, through the REST handlers' own cores —
//!
//! - `summary`: `collection::summary` / `wishlist::summary` over `resolve_set_scope`
//!   (`GET …/summary`, and `/api/u/{handle}[/wishlist]/{game}/summary`);
//! - `sets`: `collection::owned_sets` / `wishlist::wanted_sets` (`GET …/sets`, and the
//!   public mirrors);
//! - `set_drops` / `set_subtypes`: one set's held cards grouped by Secret Lair drop or by
//!   treatment — `collection::{owned_drop_page, owned_subtype_page}` and their wish-list
//!   twins (`GET …/sets/{code}/drops` / `…/subtypes`, and the public mirrors);
//! - `set_missing` (collection only): one set's printings the collection does not hold and
//!   what they would cost — `collection::missing_in_set_page`, a core with no REST route yet
//!   (the `sets` kind's collection rows carry the same totals, from
//!   `collection::missing_totals_by_set` over that page's sets);
//! - `product_sets`: the per-set sealed-product tiles — `collection::owned_product_sets` /
//!   `wishlist::wanted_product_sets` (`GET …/products/sets`, and the public mirrors);
//! - `breakdown`: `collection::breakdown_body` / `wishlist::breakdown_body`;
//! - `value_history`, `value_change`, `movers` (collection only):
//!   `collection::{value_history_body, value_change_body, movers_body}`.
//!
//! The four `*_body` cores answer through the analytics response cache (each under its
//! surface's holdings version, as on REST), and their REST routes are the per-user
//! **Analytics** rate class; `/api/mcp` is one path in the General bucket, so those kinds
//! charge the class here ([`rate::HOLDINGS_ANALYSIS`]) — after the argument-shape checks,
//! before any read — while the rest, General on REST too, charge nothing extra.
//!
//! The kinds that report a bulk figure (`summary`, `sets`, `breakdown`) take the REST
//! routes' `bulk_max_cents` — the per-copy cutoff the app sends from the user's setting —
//! resolved through the REST seam (`resolve_bulk_threshold_cents`), so the same cutoff gives
//! the same figure in both; the answer names the cutoff applied (`bulk_cutoff_cents`).
//!
//! `handle` reads another user's public list for every kind the public API mirrors
//! (`summary`, `sets`, `set_drops`, `set_subtypes`, `product_sets`) and for `set_missing`
//! (whose figures are computed from the same public holdings), through the public
//! routes' visibility gate ([`super::public_handle::public_list_owner`]).
//!
//! The answer is one envelope, `{ list, kind, handle, <kind>: {...} }`; the compact,
//! bounded projections are in [`project`].

mod project;

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::collection::{MoversParams, ValueChangeParams};
use crate::handlers::shared::breakdown::BreakdownParams;
use crate::handlers::shared::valuation::{MAX_BULK_THRESHOLD_CENTS, resolve_bulk_threshold_cents};
use crate::handlers::shared::{
    CollectionDropGroup, CollectionSubtypeGroup, ListParams, Page, PriceParams, require_game,
    resolve_set_scope,
};
use crate::handlers::{collection, wishlist};

use super::adjust::HoldingList;
use super::holdings_list::MAX_SET_CHARS;
use super::public_handle::{MAX_HANDLE_CHARS, public_handle, public_list_owner};
use super::{
    ToolContext, ToolFailure, check_len, check_range, input_schema, rate, read_only, resolve_game,
    trimmed,
};

use project::{
    GROUPS_PER_PAGE, Grouping, MAX_GROUP_CARDS, MAX_HISTORY_POINTS, MISSING_PER_PAGE, SETS_PER_PAGE,
};

pub const NAME: &str = "get_holdings_analysis";
/// Highest `page` a paged kind accepts.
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
    /// One set's held cards grouped by Secret Lair drop (sets with `has_drops`).
    SetDrops,
    /// One set's held cards grouped by treatment (borderless, showcase, …).
    SetSubtypes,
    /// The printings of one set the collection does not hold, and what they would cost
    /// (collection only).
    SetMissing,
    /// Per-set sealed-product copies and value, newest set first.
    ProductSets,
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
            Self::SetDrops => "set_drops",
            Self::SetSubtypes => "set_subtypes",
            Self::SetMissing => "set_missing",
            Self::ProductSets => "product_sets",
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

    /// Whether the read exists for the collection only (price-history analytics, and what
    /// a set lacks — a wish list is wants, so nothing is missing from it).
    fn collection_only(self) -> bool {
        matches!(
            self,
            Self::ValueHistory | Self::ValueChange | Self::Movers | Self::SetMissing
        )
    }

    /// Whether a public profile mirrors it (so `handle` is allowed).
    fn public(self) -> bool {
        matches!(
            self,
            Self::Summary
                | Self::Sets
                | Self::SetDrops
                | Self::SetSubtypes
                | Self::SetMissing
                | Self::ProductSets
        )
    }

    /// Whether the read reports a bulk figure (so `bulk_max_cents` applies).
    fn reports_bulk(self) -> bool {
        matches!(self, Self::Summary | Self::Sets | Self::Breakdown)
    }

    /// Whether the read is about one set (so `set` is required).
    fn needs_set(self) -> bool {
        self.grouping().is_some() || self == Self::SetMissing
    }

    /// Whether the read groups one set's cards.
    fn grouping(self) -> Option<Grouping> {
        match self {
            Self::SetDrops => Some(Grouping::Drops),
            Self::SetSubtypes => Some(Grouping::Subtypes),
            _ => None,
        }
    }

    /// Whether the read is paged (so `page` applies).
    fn paged(self) -> bool {
        matches!(
            self,
            Self::Sets | Self::SetDrops | Self::SetSubtypes | Self::SetMissing | Self::ProductSets
        )
    }
}

/// The order kind `set_missing` lists a set's missing printings in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars", inline)]
#[serde(rename_all = "snake_case")]
pub enum MissingOrder {
    /// The priciest first (by the cheapest finish), unpriced last (the default).
    Price,
    /// Collector-number order.
    Number,
}

impl MissingOrder {
    fn token(self) -> &'static str {
        match self {
            Self::Price => "price",
            Self::Number => "number",
        }
    }

    fn core(self) -> collection::MissingSort {
        match self {
            Self::Price => collection::MissingSort::Price,
            Self::Number => collection::MissingSort::Number,
        }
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
    /// value_change, movers or set_missing).
    #[serde(default)]
    #[schemars(with = "HoldingList")]
    pub list: Option<HoldingList>,
    /// kinds "summary", "sets", "set_drops", "set_subtypes", "set_missing" and
    /// "product_sets" only: another user's public handle (e.g. "alice-0001") to read their *public* list
    /// instead of the user's own.
    #[schemars(length(max = MAX_HANDLE_CHARS))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub handle: Option<String>,
    /// A set code, e.g. "dsk": optional for kind "summary" (scopes the figures to the
    /// set), required for "set_drops" and "set_subtypes" (the set to group) and
    /// "set_missing" (the set to check).
    #[schemars(length(max = MAX_SET_CHARS))]
    #[serde(default)]
    #[schemars(with = "String")]
    pub set: Option<String>,
    /// kind "summary" with `set` only: also the set's related sub-sets (its promos,
    /// tokens, commander decks), as the app's set view can.
    #[serde(default)]
    #[schemars(with = "bool")]
    pub include_related: Option<bool>,
    /// kinds "summary", "sets" and "breakdown" only: the per-copy price cutoff, in US
    /// cents, under which a copy counts as bulk (0–1000000; default 100 = $1) — the
    /// user's bulk setting in the app, if they have changed it.
    #[schemars(range(min = 0, max = MAX_BULK_THRESHOLD_CENTS))]
    #[serde(default)]
    #[schemars(with = "i64")]
    pub bulk_max_cents: Option<i64>,
    /// kinds "sets" and "product_sets" (50 sets a page), "set_drops" and "set_subtypes"
    /// (10 groups a page) and "set_missing" (100 cards a page) only: which page (1-based,
    /// default 1).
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
    /// kind "set_missing" only: "price" (default, priciest first) or "number"
    /// (collector-number order).
    #[serde(default)]
    #[schemars(with = "MissingOrder")]
    pub sort: Option<MissingOrder>,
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
    /// The per-copy bulk cutoff (US cents) the bulk figures were split at; only for the
    /// kinds that report one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bulk_cutoff_cents: Option<i64>,
    #[serde(flatten)]
    pub result: AnalysisResult,
}

/// One result per kind, serialised under the kind's name (`"summary": {...}`).
#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AnalysisResult {
    Summary(project::SummaryOut),
    Sets(project::SetsOut),
    SetDrops(project::GroupsOut),
    SetSubtypes(project::GroupsOut),
    SetMissing(project::MissingOut),
    ProductSets(project::ProductSetsOut),
    Breakdown(project::BreakdownOut),
    ValueHistory(project::HistoryOut),
    ValueChange(project::ValueChangeOut),
    Movers(project::MoversOut),
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        format!(
            "Summaries and analytics of the user's collection (default) or wish list; `kind` \
             picks one read. \"summary\": distinct cards, copies, total value and its bulk \
             part, optionally for one `set` (with `include_related`, its sub-sets too). \
             \"sets\": each set the list holds cards in, newest first, {SETS_PER_PAGE} a page \
             (`page`; exact `total_sets`, `has_more`): cards held of the set's total (the \
             app's N/M completion), copies, value and its bulk part, and whether the set \
             has drops / treatments to group by; collection rows also carry \
             `missing_cards` and `missing_value_usd` (`null` on the wish list, and for a set \
             whose details are not synced yet, which \"set_missing\" can't list) — \
             `missing_cards` can differ slightly from `set_cards − held_cards` (that count \
             includes printings the catalog doesn't list, and a held card and its held \
             foil-★ twin are two held cards but one printing). \"set_drops\": one `set`'s held cards \
             grouped by Secret Lair drop (a set with `has_drops`); \"set_subtypes\": one \
             `set`'s held cards grouped by treatment (borderless, showcase, …) — \
             {GROUPS_PER_PAGE} groups a page, in the set's order (exact `total_groups`), each \
             with its held printings and copies and up to {MAX_GROUP_CARDS} of the printings \
             (`held_cards` exact; only groups with a held card appear — get_set's drops give \
             each drop's full size, for completion). \"set_missing\": one `set`'s \
             printings the collection does not hold (collection only), {MISSING_PER_PAGE} a \
             page, priciest first or `sort: \"number\"`; exact `missing_cards`, \
             `missing_value_usd` = one copy of each in its cheapest finish (the lower of \
             `usd` and `usd_foil`), unpriced ones counted in `unpriced_missing`, never as \
             zero. \"product_sets\": each set the list \
             holds sealed products in, newest first, {SETS_PER_PAGE} a page: products and \
             sealed copies held (never cards) and their value. \"breakdown\": copies and \
             value by rarity, colour identity, card type and finish, plus the ten most \
             valuable holdings by held value (price × copies). The bulk part is the copies \
             priced under `bulk_max_cents` each (default 100 = $1; pass the user's own bulk \
             setting if they changed it, so the figures match the app) for kinds summary, \
             sets and breakdown; `bulk_cutoff_cents` names the cutoff applied. Collection \
             only: \"value_history\": the current collection re-priced on past days \
             (holdings are not dated, so early days under-count a basket whose cards were \
             priced later), cards and sealed products as separate values, oldest first, at \
             the `range`'s resolution (7d and 30d daily, 1y weekly, 2y fortnightly, 3y \
             monthly, all about every two months; default 30d), at most \
             {MAX_HISTORY_POINTS} points, the newest kept (`truncated` says so). \
             \"value_change\": the value at the latest price capture and how much it moved \
             over the `window` (default week), for cards, sealed and both; a change is \
             `null` when the history is shorter than the window. \"movers\": the five \
             biggest gainers and losers over the `window` among held cards and, separately, \
             held sealed products — each the price change of ONE copy, never multiplied by \
             the copies held. `null` means unknown or unpriced, never zero. With `handle`, \
             kinds summary, sets, set_drops, set_subtypes, set_missing and product_sets read \
             another user's public list (an unknown handle and a list that is not public are the \
             same not-found). Kinds breakdown, value_history, value_change and movers only: \
             {}",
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
    include_related: bool,
    bulk_max_cents: Option<i64>,
    page: u32,
    range: Option<HistoryRange>,
    window: Option<MoveWindow>,
    sort: Option<MissingOrder>,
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
        let why = if kind == K::SetMissing {
            "a wish list is what is wanted, so nothing is missing from it (kind \"summary\" \
             with `set` says what its cards of a set would cost)"
        } else {
            "the wish list has no value or price analytics (use kind \"summary\" or \
             \"breakdown\" for what it would cost)"
        };
        return Err(ToolFailure::new(format!(
            "kind \"{}\" reads the collection only: {why}",
            kind.as_str()
        )));
    }
    let handle = public_handle(input.handle.as_deref())?.map(str::to_string);
    if handle.is_some() && !kind.public() {
        return refuse(
            "`handle`",
            "kinds \"summary\", \"sets\", \"set_drops\", \"set_subtypes\", \"set_missing\" and \
             \"product_sets\" (what a public profile shares)",
        );
    }
    let set = trimmed(input.set.as_deref());
    if set.is_some() && !(kind == K::Summary || kind.needs_set()) {
        return refuse(
            "`set`",
            "kinds \"summary\", \"set_drops\", \"set_subtypes\" and \"set_missing\"",
        );
    }
    if let Some(set) = set {
        check_len("set", set, MAX_SET_CHARS)?;
    }
    if set.is_none() && kind.needs_set() {
        let what = if kind == K::SetMissing {
            "the code of the set to check (kind \"sets\" lists the sets the collection holds; \
             list_sets every set)"
        } else {
            "the code of the set to group (kind \"sets\" says which sets have drops or \
             treatments)"
        };
        return Err(ToolFailure::new(format!(
            "kind \"{}\" needs `set`: {what}",
            kind.as_str()
        )));
    }
    if input.include_related.is_some() {
        if kind != K::Summary {
            return refuse("`include_related`", "kind \"summary\"");
        }
        if set.is_none() {
            return Err(ToolFailure::new(
                "`include_related` widens a `set` scope; name the `set` too",
            ));
        }
    }
    if let Some(cents) = input.bulk_max_cents {
        if !kind.reports_bulk() {
            return refuse(
                "`bulk_max_cents`",
                "kinds \"summary\", \"sets\" and \"breakdown\" (the ones with a bulk figure)",
            );
        }
        if !(0..=MAX_BULK_THRESHOLD_CENTS).contains(&cents) {
            return Err(ToolFailure::new(format!(
                "bulk_max_cents must be between 0 and {MAX_BULK_THRESHOLD_CENTS}"
            )));
        }
    }
    if input.page.is_some() && !kind.paged() {
        return refuse(
            "`page`",
            "kinds \"sets\", \"set_drops\", \"set_subtypes\", \"set_missing\" and \
             \"product_sets\"",
        );
    }
    let page = check_range("page", input.page.unwrap_or(1), MAX_PAGE)?;
    if input.range.is_some() && kind != K::ValueHistory {
        return refuse("`range`", "kind \"value_history\"");
    }
    if input.window.is_some() && !matches!(kind, K::ValueChange | K::Movers) {
        return refuse("`window`", "kinds \"value_change\" and \"movers\"");
    }
    if input.sort.is_some() && kind != K::SetMissing {
        return refuse("`sort`", "kind \"set_missing\"");
    }
    Ok(KindInputs {
        handle,
        // Set codes are stored lower-case (the catalog search folds them the same way).
        set: set.map(str::to_lowercase),
        include_related: input.include_related.unwrap_or(false),
        bulk_max_cents: input.bulk_max_cents,
        page,
        range: input.range,
        window: input.window,
        sort: input.sort,
    })
}

/// A by-drop REST page in the shape both groupings share.
fn drop_groups(page: Page<CollectionDropGroup>) -> Page<project::GroupIn> {
    Page {
        data: page
            .data
            .into_iter()
            .map(|g| project::GroupIn {
                slug: g.slug,
                title: g.title,
                cards: g.cards,
            })
            .collect(),
        page: page.page,
        page_size: page.page_size,
        total: page.total,
        has_more: page.has_more,
    }
}

/// A by-treatment REST page in the shape both groupings share.
fn subtype_groups(page: Page<CollectionSubtypeGroup>) -> Page<project::GroupIn> {
    Page {
        data: page
            .data
            .into_iter()
            .map(|g| project::GroupIn {
                slug: g.slug,
                title: g.title,
                cards: g.cards,
            })
            .collect(),
        page: page.page,
        page_size: page.page_size,
        total: page.total,
        has_more: page.has_more,
    }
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
        Some(handle) => public_list_owner(ctx, list, handle, &game).await?,
        None => user.id,
    };
    // The bulk cutoff, resolved through the REST routes' own seam (absent = the $1 default).
    let bulk = resolve_bulk_threshold_cents(inputs.bulk_max_cents);
    let bulk_cutoff_cents = kind
        .reports_bulk()
        .then(|| i64::try_from(bulk).ok())
        .flatten();

    let result = match kind {
        HoldingsAnalysisKind::Summary => {
            let set_codes =
                resolve_set_scope(state, &game, inputs.set.as_deref(), inputs.include_related)
                    .await?;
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
            let window = project::window(sets.data, u64::from(inputs.page));
            // The collection's rows also carry what each set lacks: read for this page's
            // sets only (two queries, whatever the page holds). A wish list is wants, so
            // nothing is missing from it.
            let missing = match list {
                HoldingList::Collection => {
                    let codes: Vec<String> =
                        window.items.iter().map(|set| set.code.clone()).collect();
                    Some(
                        collection::missing_totals_by_set(&state.db, user_id, &game, &codes)
                            .await?,
                    )
                }
                HoldingList::Wishlist => None,
            };
            AnalysisResult::Sets(project::sets(ctx.links, &game, window, missing.as_ref()))
        }
        HoldingsAnalysisKind::SetMissing => {
            // `kind_inputs` requires the set and refuses the wish list.
            let set = inputs.set.unwrap_or_default();
            let sort = inputs.sort.unwrap_or(MissingOrder::Price);
            let read = collection::missing_in_set_page(
                state,
                user_id,
                &game,
                &set,
                sort.core(),
                u64::from(inputs.page),
                MISSING_PER_PAGE,
            )
            .await?;
            AnalysisResult::SetMissing(project::missing(ctx.links, &game, sort.token(), read))
        }
        HoldingsAnalysisKind::SetDrops | HoldingsAnalysisKind::SetSubtypes => {
            let meta = require_game(&game)?;
            // `kind_inputs` requires the set for both groupings.
            let set = inputs.set.unwrap_or_default();
            let params = ListParams {
                page: Some(u64::from(inputs.page)),
                page_size: Some(GROUPS_PER_PAGE),
                ..ListParams::default()
            };
            let (grouping, page) = match (kind, list) {
                (HoldingsAnalysisKind::SetDrops, HoldingList::Collection) => (
                    Grouping::Drops,
                    drop_groups(
                        collection::owned_drop_page(state, meta, user_id, &game, &set, &params)
                            .await?,
                    ),
                ),
                (HoldingsAnalysisKind::SetDrops, HoldingList::Wishlist) => (
                    Grouping::Drops,
                    drop_groups(
                        wishlist::wanted_drop_page(state, meta, user_id, &game, &set, &params)
                            .await?,
                    ),
                ),
                (_, HoldingList::Collection) => (
                    Grouping::Subtypes,
                    subtype_groups(
                        collection::owned_subtype_page(state, meta, user_id, &game, &set, &params)
                            .await?,
                    ),
                ),
                (_, HoldingList::Wishlist) => (
                    Grouping::Subtypes,
                    subtype_groups(
                        wishlist::wanted_subtype_page(state, meta, user_id, &game, &set, &params)
                            .await?,
                    ),
                ),
            };
            let out = project::groups(ctx.links, &game, set, grouping, page);
            match grouping {
                Grouping::Drops => AnalysisResult::SetDrops(out),
                Grouping::Subtypes => AnalysisResult::SetSubtypes(out),
            }
        }
        HoldingsAnalysisKind::ProductSets => {
            let sets = match list {
                HoldingList::Collection => {
                    collection::owned_product_sets(state, user_id, &game).await?
                }
                HoldingList::Wishlist => {
                    wishlist::wanted_product_sets(state, user_id, &game).await?
                }
            };
            AnalysisResult::ProductSets(project::product_sets(
                ctx.links,
                &game,
                project::window(sets, u64::from(inputs.page)),
            ))
        }
        HoldingsAnalysisKind::Breakdown => {
            let params = BreakdownParams {
                bulk_max_cents: inputs.bulk_max_cents,
            };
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
        bulk_cutoff_cents,
        result,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_KINDS: [HoldingsAnalysisKind; 10] = [
        HoldingsAnalysisKind::Summary,
        HoldingsAnalysisKind::Sets,
        HoldingsAnalysisKind::SetDrops,
        HoldingsAnalysisKind::SetSubtypes,
        HoldingsAnalysisKind::SetMissing,
        HoldingsAnalysisKind::ProductSets,
        HoldingsAnalysisKind::Breakdown,
        HoldingsAnalysisKind::ValueHistory,
        HoldingsAnalysisKind::ValueChange,
        HoldingsAnalysisKind::Movers,
    ];

    fn input(kind: HoldingsAnalysisKind) -> GetHoldingsAnalysisInput {
        GetHoldingsAnalysisInput {
            kind,
            list: None,
            handle: None,
            set: None,
            include_related: None,
            bulk_max_cents: None,
            page: None,
            range: None,
            window: None,
            sort: None,
            game: None,
        }
    }

    #[test]
    fn kind_inputs_belong_to_their_kind() {
        use HoldingsAnalysisKind as K;
        let summary = GetHoldingsAnalysisInput {
            set: Some(" DSK ".into()),
            handle: Some(" alice-0001 ".into()),
            include_related: Some(true),
            bulk_max_cents: Some(25),
            ..input(K::Summary)
        };
        let inputs = kind_inputs(&summary).expect("valid");
        assert_eq!(inputs.set.as_deref(), Some("dsk"));
        assert_eq!(inputs.handle.as_deref(), Some("alice-0001"));
        assert!(inputs.include_related);
        assert_eq!(inputs.bulk_max_cents, Some(25));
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
            (
                GetHoldingsAnalysisInput {
                    bulk_max_cents: Some(50),
                    ..input(K::ProductSets)
                },
                "`bulk_max_cents`",
            ),
            (
                GetHoldingsAnalysisInput {
                    include_related: Some(true),
                    set: Some("sld".into()),
                    ..input(K::SetDrops)
                },
                "`include_related`",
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
        // `include_related` widens a set scope, so it needs one.
        let unscoped = GetHoldingsAnalysisInput {
            include_related: Some(true),
            ..input(K::Summary)
        };
        assert!(kind_inputs(&unscoped).is_err());
    }

    #[test]
    fn the_groupings_need_a_set_and_page_by_group() {
        use HoldingsAnalysisKind as K;
        for kind in [K::SetDrops, K::SetSubtypes] {
            let failure = kind_inputs(&input(kind)).expect_err("needs a set");
            assert!(failure.0.contains("needs `set`"), "{}", failure.0);
            let call = GetHoldingsAnalysisInput {
                set: Some(" SLD ".into()),
                page: Some(3),
                handle: Some("bob-0002".into()),
                list: Some(HoldingList::Wishlist),
                ..input(kind)
            };
            let inputs = kind_inputs(&call).expect("valid");
            assert_eq!(inputs.set.as_deref(), Some("sld"));
            assert_eq!(inputs.page, 3);
            assert_eq!(inputs.handle.as_deref(), Some("bob-0002"));
        }
        let call = GetHoldingsAnalysisInput {
            page: Some(2),
            handle: Some("bob-0002".into()),
            ..input(K::ProductSets)
        };
        assert!(kind_inputs(&call).is_ok());
    }

    #[test]
    fn set_missing_needs_a_set_reads_the_collection_and_owns_sort() {
        use HoldingsAnalysisKind as K;
        let failure = kind_inputs(&input(K::SetMissing)).expect_err("needs a set");
        assert!(failure.0.contains("needs `set`"), "{}", failure.0);
        assert!(failure.0.contains("set to check"), "{}", failure.0);

        // A handle (a public collection), a page and a sort are its own.
        let call = GetHoldingsAnalysisInput {
            set: Some(" DSK ".into()),
            page: Some(4),
            handle: Some("bob-0002".into()),
            sort: Some(MissingOrder::Number),
            ..input(K::SetMissing)
        };
        let inputs = kind_inputs(&call).expect("valid");
        assert_eq!(inputs.set.as_deref(), Some("dsk"));
        assert_eq!(inputs.page, 4);
        assert_eq!(inputs.handle.as_deref(), Some("bob-0002"));
        assert_eq!(inputs.sort, Some(MissingOrder::Number));

        // The wish list is wants: nothing is missing from it.
        let call = GetHoldingsAnalysisInput {
            set: Some("dsk".into()),
            list: Some(HoldingList::Wishlist),
            ..input(K::SetMissing)
        };
        let failure = kind_inputs(&call).expect_err("collection only");
        assert!(failure.0.contains("collection only"), "{}", failure.0);

        // `sort` belongs to set_missing alone; the inputs of other kinds are refused on it.
        for kind in ALL_KINDS.into_iter().filter(|k| *k != K::SetMissing) {
            let call = GetHoldingsAnalysisInput {
                set: Some("dsk".into()),
                sort: Some(MissingOrder::Price),
                ..input(kind)
            };
            // (`set` is refused first on the kinds that take none.)
            let failure = kind_inputs(&call).expect_err("refused");
            assert!(
                failure.0.starts_with("`sort`") || failure.0.starts_with("`set`"),
                "{kind:?}: {}",
                failure.0
            );
        }
        let call = GetHoldingsAnalysisInput {
            sort: Some(MissingOrder::Price),
            ..input(K::Sets)
        };
        assert!(
            kind_inputs(&call)
                .expect_err("refused")
                .0
                .starts_with("`sort`")
        );
        for (field, call) in [
            (
                "`bulk_max_cents`",
                GetHoldingsAnalysisInput {
                    set: Some("dsk".into()),
                    bulk_max_cents: Some(50),
                    ..input(K::SetMissing)
                },
            ),
            (
                "`include_related`",
                GetHoldingsAnalysisInput {
                    set: Some("dsk".into()),
                    include_related: Some(true),
                    ..input(K::SetMissing)
                },
            ),
            (
                "`range`",
                GetHoldingsAnalysisInput {
                    set: Some("dsk".into()),
                    range: Some(HistoryRange::Week),
                    ..input(K::SetMissing)
                },
            ),
            (
                "`window`",
                GetHoldingsAnalysisInput {
                    set: Some("dsk".into()),
                    window: Some(MoveWindow::Week),
                    ..input(K::SetMissing)
                },
            ),
        ] {
            let failure = kind_inputs(&call).expect_err(field);
            assert!(failure.0.starts_with(field), "{}", failure.0);
        }
        for order in [MissingOrder::Price, MissingOrder::Number] {
            let parsed: MissingOrder =
                serde_json::from_value(serde_json::json!(order.token())).expect("round trip");
            assert_eq!(parsed, order);
        }
    }

    #[test]
    fn the_bulk_cutoff_is_bounded_like_the_apps_setting() {
        use HoldingsAnalysisKind as K;
        for kind in [K::Summary, K::Sets, K::Breakdown] {
            for cents in [0, 100, MAX_BULK_THRESHOLD_CENTS] {
                let call = GetHoldingsAnalysisInput {
                    bulk_max_cents: Some(cents),
                    ..input(kind)
                };
                assert!(kind_inputs(&call).is_ok(), "{kind:?} {cents}");
            }
            for cents in [-1, MAX_BULK_THRESHOLD_CENTS + 1] {
                let call = GetHoldingsAnalysisInput {
                    bulk_max_cents: Some(cents),
                    ..input(kind)
                };
                let failure = kind_inputs(&call).expect_err("out of range");
                assert!(failure.0.contains("between 0 and"), "{}", failure.0);
            }
        }
        let bulk_kinds: Vec<_> = ALL_KINDS.into_iter().filter(|k| k.reports_bulk()).collect();
        assert_eq!(bulk_kinds, [K::Summary, K::Sets, K::Breakdown]);
        // Absent is the REST default, a given cutoff passes through unchanged.
        assert_eq!(resolve_bulk_threshold_cents(None), 100);
        assert_eq!(resolve_bulk_threshold_cents(Some(25)), 25);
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
        for kind in [K::Summary, K::Sets, K::Breakdown, K::ProductSets] {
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
        for kind in [K::Sets, K::ProductSets] {
            for page in [0, MAX_PAGE + 1] {
                let call = GetHoldingsAnalysisInput {
                    page: Some(page),
                    ..input(kind)
                };
                assert!(kind_inputs(&call).is_err(), "{page}");
            }
        }
        let call = GetHoldingsAnalysisInput {
            set: Some("s".repeat(MAX_SET_CHARS + 1)),
            ..input(K::Summary)
        };
        assert!(kind_inputs(&call).is_err());
        let call = GetHoldingsAnalysisInput {
            set: Some("s".repeat(MAX_SET_CHARS + 1)),
            ..input(K::SetDrops)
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
        for kind in ALL_KINDS {
            let parsed: HoldingsAnalysisKind =
                serde_json::from_value(serde_json::json!(kind.as_str())).expect("round trip");
            assert_eq!(parsed, kind);
        }
    }

    #[test]
    fn only_the_rest_analytics_kinds_are_charged() {
        use HoldingsAnalysisKind as K;
        let charged: Vec<_> = ALL_KINDS.into_iter().filter(|k| k.is_analytics()).collect();
        assert_eq!(
            charged,
            [K::Breakdown, K::ValueHistory, K::ValueChange, K::Movers]
        );
        // Every kind a public profile mirrors is a General read on REST.
        assert!(
            ALL_KINDS
                .into_iter()
                .all(|k| !(k.public() && k.is_analytics()))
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
            "10 groups a page",
            "up to 30 of the printings",
            "never cards",
            "`bulk_max_cents`",
            "default 100 = $1",
            "same not-found",
            "30 calls a minute",
            "never zero",
            "\"set_missing\"",
            "100 a page",
            "`sort: \"number\"`",
            "cheapest finish",
            "`unpriced_missing`",
            "`missing_cards` and `missing_value_usd` (`null` on the wish list, and for a set \
             whose details are not synced yet",
            "set_cards − held_cards",
            "set_subtypes, set_missing and product_sets",
        ] {
            assert!(description.contains(phrase), "{phrase}");
        }
        assert!(!description.contains("under $1 each"));
    }
}
