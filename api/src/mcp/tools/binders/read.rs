//! `list_binders` / `get_binder`: the caller's binders through the binder pages' cores —
//! [`user_binders`] (the list's body) and [`load_binder`] + [`binder_detail_with_orphans`] with the owner's
//! viewer (the detail's body: its summary, `missing_from_collection` flags and the fill's dry
//! run, `fill_copy`, are the route's own). A General-class read, as on REST.
//!
//! `get_binder` reshapes the detail for an assistant: the filled slots (`cards`) and the
//! reserved ones (`gaps`) in the order a reader meets them (the cover's pockets first, then the
//! pages), each with a human locator ([`super::at`]), chosen by `show` and paged by `page` /
//! `limit` with exact totals. A slot or reservation whose card left the catalog is counted
//! (`unknown_cards` / `unknown_gaps`), never listed — the detail leaves an orphaned reservation
//! out, so its count is [`binder_detail_with_orphans`]' own, taken from the very rows the
//! detail read (never a second, later count).

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use sea_orm::prelude::DateTimeUtc;
use serde::{Deserialize, Serialize};

use crate::handlers::binders::{
    BinderFillCopy, BinderSummary, BinderViewer, binder_detail_with_orphans, display_order,
    load_binder, user_binders,
};

use super::super::super::dto::{CardLine, truncate_chars};
use super::super::decks::MAX_DESCRIPTION_CHARS;
use super::super::{ToolContext, ToolFailure, check_range, input_schema, read_only, resolve_game};
use super::{at, resolve_binder_id};

pub const LIST_NAME: &str = "list_binders";
pub const GET_NAME: &str = "get_binder";
/// Rows per list when the call names no `limit`.
pub const DEFAULT_LIMIT: u16 = 100;
/// Most rows one list of one page returns.
pub const MAX_LIMIT: u16 = 250;
/// Highest `page` accepted (a binder holds at most 1,092 slots).
pub const MAX_PAGE: u32 = 1_100;

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct ListBindersInput {
    /// Default "mtg", the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

// Which of the binder's lists to return — described on the parameter.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "lowercase")]
pub enum BinderShow {
    #[default]
    All,
    Cards,
    Gaps,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct GetBinderInput {
    /// From list_binders.
    #[schemars(range(min = 1))]
    pub binder_id: i64,
    /// Default "all".
    #[serde(default)]
    #[schemars(with = "BinderShow")]
    pub show: Option<BinderShow>,
    /// Rows per list. Default 100.
    #[schemars(range(min = 1, max = MAX_LIMIT))]
    #[serde(default)]
    #[schemars(with = "u16")]
    pub limit: Option<u16>,
    #[schemars(range(min = 1, max = MAX_PAGE))]
    #[serde(default)]
    #[schemars(with = "u32")]
    pub page: Option<u32>,
    /// Default "mtg", the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

/// One binder as the list gives it.
#[derive(Debug, Serialize)]
pub struct ListedBinder {
    pub binder_id: i32,
    pub name: String,
    /// Cut to 200 characters (get_binder returns it whole).
    pub description: Option<String>,
    pub linked: bool,
    pub is_public: bool,
    pub rows: i32,
    pub cols: i32,
    pub cover_slots: i32,
    /// Copies (filled pockets).
    pub card_count: i64,
    pub value_usd: Option<String>,
    pub updated_at: DateTimeUtc,
    pub url: String,
}

#[derive(Debug, Serialize)]
pub struct ListBindersOutput {
    pub binders: Vec<ListedBinder>,
    pub total: usize,
}

/// A binder's header, as get_binder gives it.
#[derive(Debug, Serialize)]
pub struct BinderHeader {
    pub binder_id: i32,
    pub name: String,
    pub description: Option<String>,
    pub linked: bool,
    pub is_public: bool,
    pub rows: i32,
    pub cols: i32,
    pub cover_slots: i32,
    pub url: String,
}

/// One page of one of a binder's lists.
#[derive(Debug, Serialize)]
pub struct BinderList<T> {
    pub items: Vec<T>,
    /// Rows in the whole list.
    pub total: usize,
    /// Whether a later page has more.
    pub has_more: bool,
}

/// A filled pocket: one copy.
#[derive(Debug, Serialize)]
pub struct BinderCardRow {
    pub at: String,
    pub position: i32,
    #[serde(flatten)]
    pub card: CardLine,
    pub foil: bool,
    /// Set (to `true`) only when the user's collection no longer covers this copy.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub missing_from_collection: bool,
}

/// A gap: a reserved, empty pocket waiting for a card.
#[derive(Debug, Serialize)]
pub struct BinderGapRow {
    pub at: String,
    pub position: i32,
    #[serde(flatten)]
    pub card: CardLine,
    /// The copy fill_binder_gaps would place here now; `null` = a gap to buy.
    pub fill_copy: Option<BinderFillCopy>,
}

#[derive(Debug, Serialize)]
pub struct GetBinderOutput {
    pub binder: BinderHeader,
    pub summary: BinderSummary,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cards: Option<BinderList<BinderCardRow>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gaps: Option<BinderList<BinderGapRow>>,
    pub page: u32,
    /// Filled pockets whose card left the catalog (counted, not listed).
    #[serde(skip_serializing_if = "is_zero")]
    pub unknown_cards: u64,
    /// Reserved pockets whose card left the catalog (counted, not listed).
    #[serde(skip_serializing_if = "is_zero")]
    pub unknown_gaps: u64,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde's `skip_serializing_if` passes `&u64`
fn is_zero(n: &u64) -> bool {
    *n == 0
}

pub fn list_tool() -> Tool {
    Tool::new(
        LIST_NAME,
        "The user's binders, most recently updated first (every one, at most 100 a game): name, \
         the description cut to 200 characters, `linked` (its pockets hold copies of the user's \
         collection; otherwise a standalone binder of any cards), whether it is public, the \
         page shape (`rows` × `cols` pockets a page, plus `cover_slots` cover pockets), copies \
         and value. A `binder_id` is what the other binder tools take; get_binder lists the \
         cards and the gaps.",
        input_schema::<ListBindersInput>(),
    )
    .with_title("List binders")
    .with_annotations(read_only("List binders"))
}

pub fn get_tool() -> Tool {
    Tool::new(
        GET_NAME,
        "Read one of the user's binders: header, summary and two lists in reading order \
         (the cover, then the pages), `at` saying where (\"page 3, pocket 5\", \"cover, pocket \
         1\"): `cards`, the filled pockets (`missing_from_collection`: a copy the collection no \
         longer covers), and `gaps`, the reserved empty pockets — what's left to finish it. A \
         gap's `fill_copy` is the copy fill_binder_gaps would place now; the rest are the gaps \
         to buy (get_buy_list with source \"binder\"). A value is a floor while its unpriced \
         count is above 0. `page` / `limit` page each list shown (exact `total`).",
        input_schema::<GetBinderInput>(),
    )
    .with_title("Get binder")
    .with_annotations(read_only("Get binder"))
}

pub async fn list(
    ctx: &ToolContext<'_>,
    input: ListBindersInput,
) -> Result<ListBindersOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let binders = user_binders(&ctx.state.db, ctx.principal.user.id, &game).await?;
    let binders: Vec<ListedBinder> = binders
        .into_iter()
        .map(|b| ListedBinder {
            url: ctx.links.binder_page(&b.game, b.id),
            binder_id: b.id,
            name: b.name,
            description: b
                .description
                .map(|d| truncate_chars(&d, MAX_DESCRIPTION_CHARS)),
            linked: b.linked,
            is_public: b.is_public,
            rows: b.rows,
            cols: b.cols,
            cover_slots: b.cover_slots,
            card_count: b.card_count,
            value_usd: b.value_usd,
            updated_at: b.updated_at,
        })
        .collect();
    Ok(ListBindersOutput {
        total: binders.len(),
        binders,
    })
}

pub async fn get(
    ctx: &ToolContext<'_>,
    input: GetBinderInput,
) -> Result<GetBinderOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let binder_id = resolve_binder_id(input.binder_id)?;
    let show = input.show.unwrap_or_default();
    let limit = usize::from(check_range(
        "limit",
        input.limit.unwrap_or(DEFAULT_LIMIT),
        MAX_LIMIT,
    )?);
    let page = check_range("page", input.page.unwrap_or(1), MAX_PAGE)?;

    let db = &ctx.state.db;
    // A binder that isn't the caller's (or this game's) is the one "binder not found".
    let binder = load_binder(db, ctx.principal.user.id, &game, binder_id).await?;
    let (detail, orphans) =
        binder_detail_with_orphans(db, &binder, None, BinderViewer::Owner).await?;
    let (rows, cols) = (detail.rows, detail.cols);

    let mut filled: Vec<BinderCardRow> = Vec::with_capacity(detail.slots.len());
    let mut unknown_cards = 0u64;
    for slot in detail.slots {
        let Some(card) = slot.card else {
            unknown_cards += 1;
            continue;
        };
        filled.push(BinderCardRow {
            at: at(slot.position, rows, cols),
            position: slot.position,
            card: CardLine::from(card),
            foil: slot.foil,
            missing_from_collection: slot.missing_from_collection == Some(true),
        });
    }
    filled.sort_by_key(|row| display_order(row.position));
    let mut gaps: Vec<BinderGapRow> = detail
        .reserved
        .into_iter()
        .map(|gap| BinderGapRow {
            at: at(gap.position, rows, cols),
            position: gap.position,
            card: CardLine::from(gap.card),
            fill_copy: gap.fill_copy,
        })
        .collect();
    gaps.sort_by_key(|row| display_order(row.position));
    let unknown_gaps = orphans.reserved;

    let wants_cards = matches!(show, BinderShow::All | BinderShow::Cards);
    let wants_gaps = matches!(show, BinderShow::All | BinderShow::Gaps);
    Ok(GetBinderOutput {
        binder: BinderHeader {
            url: ctx.links.binder_page(&detail.game, detail.id),
            binder_id: detail.id,
            name: detail.name,
            description: detail.description,
            linked: detail.linked,
            is_public: detail.is_public,
            rows,
            cols,
            cover_slots: detail.cover_slots,
        },
        summary: detail.summary,
        cards: wants_cards.then(|| page_of(filled, page, limit)),
        gaps: wants_gaps.then(|| page_of(gaps, page, limit)),
        page,
        unknown_cards,
        unknown_gaps,
    })
}

/// Page `page` (1-based) of `limit` rows of `rows`, with the whole list's count.
fn page_of<T>(rows: Vec<T>, page: u32, limit: usize) -> BinderList<T> {
    let total = rows.len();
    let skip = (page as usize - 1).saturating_mul(limit);
    BinderList {
        has_more: skip.saturating_add(limit) < total,
        items: rows.into_iter().skip(skip).take(limit).collect(),
        total,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_of_a_list_keeps_the_whole_lists_count() {
        let rows: Vec<i32> = (0..250).collect();
        let first = page_of(rows.clone(), 1, 100);
        assert_eq!(
            (first.items.len(), first.total, first.has_more),
            (100, 250, true)
        );
        assert_eq!(first.items[0], 0);
        let last = page_of(rows.clone(), 3, 100);
        assert_eq!((last.items.len(), last.has_more), (50, false));
        assert_eq!(last.items[0], 200);
        let past = page_of(rows, 4, 100);
        assert!(past.items.is_empty());
        assert!(!past.has_more);
    }
}
