//! `list_releases`: what a game is releasing (or recently released) inside a date window,
//! through the release calendar's core behind `GET /api/games/{game}/releases`
//! ([`crate::handlers::catalog::release_calendar`], which reads the one definition of "a
//! release worth listing" in [`crate::catalog::releases`]).
//!
//! The window's defaults, its 366-day cap and its validation messages are the core's — this
//! tool only passes `from` / `to` through. What it changes is the **shape**: the REST payload
//! nests every set's sealed products and precon decks whole (prices, images, colour
//! identities…), which is what a calendar page renders and far more than an assistant needs
//! to answer "what's coming out?". So each entry is projected to its identity, date, size
//! and a capped list of the decks / products it ships (with exact counts), plus a link to
//! its page. Read-only, over the public catalog — the same answer for every caller.

use chrono::SecondsFormat;
use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::catalog::{
    ReleaseCalendarResponse, ReleaseParams, SecretLairDropReleaseResponse, SetReleaseResponse,
    release_calendar,
};
use crate::mcp::dto::Links;

use super::{ToolContext, ToolFailure, input_schema, read_only, resolve_game};

pub const NAME: &str = "list_releases";

/// Most sets, and separately most Secret Lair drops, one call reports; the rest (the latest
/// ones — both lists are date-ascending) are counted in `sets_omitted` /
/// `secret_lair_drops_omitted`. A year holds a few dozen sets but can hold well over a hundred
/// drops; an assistant that sees a cut asks again from a later `from`.
pub const MAX_ENTRIES: usize = 100;
/// Most preconstructed-deck names listed per set (the exact total is `precon_count`).
pub const MAX_PRECON_NAMES: usize = 10;
/// Most sealed-product names listed per set or drop (the exact total is `product_count`): a
/// big expansion ships dozens of products, and the assistant needs a sample, not a catalogue.
pub const MAX_PRODUCT_NAMES: usize = 8;

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct ListReleasesInput {
    /// First day of the window, `YYYY-MM-DD`, inclusive. Default: today (UTC). A past date
    /// works — use one to answer "what released recently".
    #[serde(default)]
    #[schemars(with = "String")]
    pub from: Option<String>,
    /// Last day of the window, `YYYY-MM-DD`, inclusive. Default: `from` + 90 days. The window
    /// spans at most 366 days (so `to` is at most 365 days after `from`).
    #[serde(default)]
    #[schemars(with = "String")]
    pub to: Option<String>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ListReleasesOutput {
    /// The window answered (`YYYY-MM-DD`, inclusive), as the defaults resolved it.
    pub from: String,
    pub to: String,
    /// The game's release calendar page on the site.
    pub calendar_url: String,
    /// Sets releasing inside the window, date then code ascending.
    pub sets: Vec<SetRelease>,
    /// Sets past [`MAX_ENTRIES`] left out (the latest ones); absent when none were.
    #[serde(skip_serializing_if = "is_zero")]
    pub sets_omitted: usize,
    /// Secret Lair drops with cards releasing inside the window, date then title ascending.
    pub secret_lair_drops: Vec<DropRelease>,
    /// Drops past [`MAX_ENTRIES`] left out (the latest ones); absent when none were.
    #[serde(skip_serializing_if = "is_zero")]
    pub secret_lair_drops_omitted: usize,
}

/// One set's release.
#[derive(Debug, Serialize)]
pub struct SetRelease {
    pub code: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub set_type: Option<String>,
    /// `YYYY-MM-DD`, the catalog's own date.
    pub released_at: String,
    /// Cards in the set as the catalog holds it (0 when none are listed yet).
    pub card_count: i32,
    /// The set is a Secret Lair release of its own (e.g. The Zeta Set); absent otherwise.
    #[serde(skip_serializing_if = "is_false")]
    pub secret_lair: bool,
    /// The set's page on the site.
    pub url: String,
    /// Preconstructed decks shipping with the set (its child sets included): the exact
    /// count, and up to [`MAX_PRECON_NAMES`] names. Both absent when there are none.
    #[serde(skip_serializing_if = "is_zero")]
    pub precon_count: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub precons: Vec<String>,
    /// Sealed products shipping with the set: the exact count, and up to
    /// [`MAX_PRODUCT_NAMES`] names. Both absent when there are none.
    #[serde(skip_serializing_if = "is_zero")]
    pub product_count: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub products: Vec<String>,
}

/// One Secret Lair drop's release.
#[derive(Debug, Serialize)]
pub struct DropRelease {
    pub title: String,
    /// `YYYY-MM-DD`: the earliest date among the drop's cards inside the window.
    pub released_at: String,
    /// The drop's real first date, present only when it lies before `released_at` (the
    /// window holds only later cards of a drop that began earlier).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_released_at: Option<String>,
    /// Wizards' **usual** online sale schedule for the drop (a convention, not an announced
    /// time); absent when it can't be trusted to apply.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usual_sale: Option<UsualSale>,
    /// Sealed products that are this drop: the exact count, and up to
    /// [`MAX_PRODUCT_NAMES`] names. Both absent when the catalog holds none yet.
    #[serde(skip_serializing_if = "is_zero")]
    pub product_count: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub products: Vec<String>,
    /// The drop on its set page on the site.
    pub url: String,
}

/// A drop's usual sale schedule, as UTC instants (RFC 3339).
#[derive(Debug, Serialize)]
pub struct UsualSale {
    pub queue_opens_at: String,
    pub starts_at: String,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

fn is_false(b: &bool) -> bool {
    !*b
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        "List what a game releases inside a date window: sets (with their preconstructed \
         decks and sealed products) and Secret Lair drops — for \"what's coming out?\" and, \
         with a past `from`, \"what released recently?\". `from`/`to` are inclusive \
         YYYY-MM-DD dates; `from` defaults to today (UTC), `to` to `from` + 90 days, and the \
         window may span at most 366 days. The answer echoes the resolved window. This is a \
         calendar of the catalog's own dates, not a spoiler or preview feed: it lists what \
         the catalog knows, so a far-future window may be sparse. Each set carries its \
         code, type, release date, card count, page link and up to 10 precon / 8 product \
         names with exact counts; a set with `secret_lair: true` is a Secret Lair release of \
         its own. A drop's `released_at` is its earliest card date in the window \
         (`first_released_at` appears when the drop actually began earlier); `usual_sale` is \
         when Wizards' online sale usually opens (queue, then start) — a convention, not an \
         announced time, so call it the usual schedule. At most 100 sets and 100 drops: \
         `sets_omitted` / `secret_lair_drops_omitted` count the latest ones left out — ask \
         again with a later `from`. Use a set's `code` in search_cards' `filter` as \
         `set:<code>` to list its cards.",
        input_schema::<ListReleasesInput>(),
    )
    .with_title("List releases")
    .with_annotations(read_only("List releases"))
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: ListReleasesInput,
) -> Result<ListReleasesOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let params = ReleaseParams {
        from: input.from,
        to: input.to,
    };
    let calendar = release_calendar(ctx.state, &game, &params).await?;
    Ok(project(ctx.links, &game, calendar))
}

/// Project the calendar response to the tool's compact shape (pure, so the caps are
/// unit-testable).
fn project(links: &Links, game: &str, calendar: ReleaseCalendarResponse) -> ListReleasesOutput {
    let (sets, sets_omitted) = capped(calendar.sets, MAX_ENTRIES);
    let (drops, drops_omitted) = capped(calendar.secret_lair_drops, MAX_ENTRIES);
    ListReleasesOutput {
        calendar_url: links.releases_page(game),
        from: calendar.from,
        to: calendar.to,
        sets: sets
            .into_iter()
            .map(|release| set_release(links, game, release))
            .collect(),
        sets_omitted,
        secret_lair_drops: drops
            .into_iter()
            .map(|release| drop_release(links, game, release))
            .collect(),
        secret_lair_drops_omitted: drops_omitted,
    }
}

fn set_release(links: &Links, game: &str, release: SetReleaseResponse) -> SetRelease {
    let set = release.set;
    let (precon_count, precons) = names(
        release.precons.into_iter().map(|p| p.name),
        MAX_PRECON_NAMES,
    );
    let (product_count, products) = names(
        release.products.into_iter().map(|p| p.name),
        MAX_PRODUCT_NAMES,
    );
    SetRelease {
        url: links.set_page(game, &set.code),
        code: set.code,
        name: set.name,
        set_type: set.set_type,
        released_at: release.released_at,
        card_count: set.card_count,
        secret_lair: release.secret_lair,
        precon_count,
        precons,
        product_count,
        products,
    }
}

fn drop_release(links: &Links, game: &str, release: SecretLairDropReleaseResponse) -> DropRelease {
    let (product_count, products) = names(
        release.products.into_iter().map(|p| p.name),
        MAX_PRODUCT_NAMES,
    );
    DropRelease {
        url: links.drop_page(game, &release.set_code, &release.title),
        first_released_at: (release.first_released_at < release.released_at)
            .then_some(release.first_released_at),
        usual_sale: release.sale.map(|sale| UsualSale {
            queue_opens_at: sale
                .queue_opens_at
                .to_rfc3339_opts(SecondsFormat::Secs, true),
            starts_at: sale.starts_at.to_rfc3339_opts(SecondsFormat::Secs, true),
        }),
        title: release.title,
        released_at: release.released_at,
        product_count,
        products,
    }
}

/// Keep the first `max` items; report how many were cut.
fn capped<T>(mut items: Vec<T>, max: usize) -> (Vec<T>, usize) {
    let omitted = items.len().saturating_sub(max);
    items.truncate(max);
    (items, omitted)
}

/// The exact count of `items`, and the first `max` of them.
fn names(items: impl ExactSizeIterator<Item = String>, max: usize) -> (usize, Vec<String>) {
    let count = items.len();
    (count, items.take(max).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capped_reports_what_it_cut() {
        assert_eq!(capped(vec![1, 2, 3], 5), (vec![1, 2, 3], 0));
        assert_eq!(capped(vec![1, 2, 3], 2), (vec![1, 2], 1));
        assert_eq!(capped(Vec::<i32>::new(), 2), (vec![], 0));
    }

    #[test]
    fn names_keep_the_exact_count_and_a_capped_sample() {
        let many: Vec<String> = (0..12).map(|i| format!("deck {i}")).collect();
        let (count, sample) = names(many.into_iter(), MAX_PRODUCT_NAMES);
        assert_eq!(count, 12);
        assert_eq!(sample.len(), MAX_PRODUCT_NAMES);
        assert_eq!(sample[0], "deck 0");
        let (count, sample) = names(Vec::new().into_iter(), MAX_PRODUCT_NAMES);
        assert_eq!((count, sample.len()), (0, 0));
    }

    #[test]
    fn a_projected_drop_reports_an_earlier_first_date_and_the_usual_sale() {
        let links = Links::new("https://cards.example");
        let drop = |released_at: &str, first: &str| SecretLairDropReleaseResponse {
            slug: "s".into(),
            title: "Bob Ross".into(),
            set_code: "sld".into(),
            released_at: released_at.into(),
            first_released_at: first.into(),
            products: Vec::new(),
            sale: None,
        };
        let straggler = drop_release(&links, "mtg", drop("2026-03-02", "2026-01-05"));
        assert_eq!(straggler.first_released_at.as_deref(), Some("2026-01-05"));
        assert_eq!(
            straggler.url,
            "https://cards.example/cards/mtg/sets/sld?drop=Bob%20Ross"
        );
        let first = drop_release(&links, "mtg", drop("2026-03-02", "2026-03-02"));
        assert_eq!(first.first_released_at, None);
        let json = serde_json::to_value(&first).expect("serializes");
        assert!(json.get("first_released_at").is_none());
        assert!(json.get("usual_sale").is_none());
        assert!(json.get("product_count").is_none());
    }
}
