//! DB-backed XML sitemaps advertising the public catalog to crawlers.
//!
//! A sitemap **index** (`GET /sitemap.xml`) points at child sitemaps for the
//! static/landing pages (including each game's flat sealed-product browse), every
//! card set (plus every sealed-catalog set that actually holds products, and every set
//! that published a preconstructed deck), the cards, the sealed products, and the
//! preconstructed decks (the last three chunked — see [`MAX_URLS_PER_SITEMAP`]).
//! The `<loc>`s are the SPA's own routes (e.g. `/cards/mtg/sets/blb`,
//! `/sealed/mtg/sets/blb`), built against the configured public site origin
//! ([`crate::config::Config::public_site_url`]) — not the API's `/api/...` URLs.
//! See issues #75 and #294.
//!
//! The sitemaps live at the site root (`/sitemap.xml`, `/sitemaps/...`) so the
//! strict sitemap-protocol scope rule ("a sitemap may only claim URLs under its own
//! directory") holds for every crawler; `robots.txt` (emitted by the web build)
//! points crawlers there. The same handlers also answer under `/api/` so the URLs
//! already submitted to search consoles keep working. A shared cache may store them
//! (they change at most daily, with the sync), so each carries a long
//! [`SITEMAP_CACHE_CONTROL`].

use std::collections::HashMap;

use axum::{
    extract::State,
    http::header,
    response::{IntoResponse, Response},
};
use sea_orm::{
    ColumnTrait, EntityTrait, Order, PaginatorTrait, QueryFilter, QueryOrder, QuerySelect,
    sea_query::NullOrdering,
};

use crate::catalog;
use crate::entities::prelude::{Card, CardSet, IngestState, PreconDeck, Product};
use crate::entities::{card, card_set, ingest_state, precon_deck, product};
use crate::error::AppError;
use crate::extract::Path;
use crate::state::AppState;

/// URLs per child sitemap. The protocol allows 50 000 / 50 MB, but Google timed out
/// fetching our 50 000-URL card chunks (issue #294) — each was a multi-megabyte
/// document built from a single large OFFSET window on a modest origin. We dropped to
/// 10 000, then to 5 000 (issue #318) for still-smaller documents that build and
/// transfer even faster; the index grows by a few dozen more entries, which is nothing
/// (an index may hold 50 000 sitemaps).
pub(crate) const MAX_URLS_PER_SITEMAP: u64 = 5_000;

/// `Content-Type` for a sitemap document.
const SITEMAP_CONTENT_TYPE: &str = "application/xml; charset=utf-8";

/// `Cache-Control` for sitemap responses. Longer-lived than the catalog default
/// because a sitemap is comparatively expensive to build (the card sitemaps scan
/// the whole `cards` table) and the underlying data turns over at most once a day
/// (the sync): a shared cache keeps it fresh for a day and may serve it stale for a
/// week while it refreshes, so crawlers hitting the sitemap almost never reach the
/// origin. Set by the handler so the public cache layer preserves it (it only fills
/// in a missing header), and errors still fall through to `no-store`.
pub const SITEMAP_CACHE_CONTROL: &str =
    "public, max-age=3600, s-maxage=86400, stale-while-revalidate=604800";

// ---------- Handlers ----------

/// `GET /sitemap.xml` (and `/api/sitemap.xml`) -> the sitemap **index**: pointers to
/// the `pages`, `sets`, per-chunk `cards`, and per-chunk `products` child sitemaps.
/// Each entry carries a `<lastmod>` of the latest card-data sync so crawlers can
/// tell when the catalog last changed. Children are always advertised at the root
/// `/sitemaps/...` path, whichever alias served the index.
pub async fn sitemap_index(State(state): State<AppState>) -> Result<Response, AppError> {
    let base = &state.config.public_site_url;
    let lastmod = latest_ingest_lastmod(&state.db).await?;
    // Count over a single indexed column (`id`) rather than the full row so the count
    // subquery stays narrow — the same `select_only()` shape this file's other queries
    // use, letting the planner satisfy the count from an index rather than the wide heap.
    let card_chunks = chunk_count(
        Card::find()
            .select_only()
            .column(card::Column::Id)
            .count(&state.db)
            .await?,
    );
    let product_chunks = chunk_count(
        Product::find()
            .select_only()
            .column(product::Column::Id)
            .count(&state.db)
            .await?,
    );
    // Preconstructed decks are public, indexable catalog pages like a card or a sealed
    // product, so they are advertised the same way. Bounded (~2 300 for MTG today), but
    // chunked all the same — the count only grows, and this costs nothing while it fits
    // in one file.
    let precon_chunks = chunk_count(
        PreconDeck::find()
            .select_only()
            .column(precon_deck::Column::Id)
            .count(&state.db)
            .await?,
    );

    let mut body = String::new();
    push_sitemap(
        &mut body,
        &format!("{base}/sitemaps/pages.xml"),
        lastmod.as_deref(),
    );
    push_sitemap(
        &mut body,
        &format!("{base}/sitemaps/sets.xml"),
        lastmod.as_deref(),
    );
    // Chunks are 1-based; zero rows means no child sitemaps of that kind at all.
    for n in 1..=card_chunks {
        push_sitemap(
            &mut body,
            &format!("{base}/sitemaps/cards-{n}.xml"),
            lastmod.as_deref(),
        );
    }
    for n in 1..=product_chunks {
        push_sitemap(
            &mut body,
            &format!("{base}/sitemaps/products-{n}.xml"),
            lastmod.as_deref(),
        );
    }
    for n in 1..=precon_chunks {
        push_sitemap(
            &mut body,
            &format!("{base}/sitemaps/precons-{n}.xml"),
            lastmod.as_deref(),
        );
    }

    Ok(xml_response(sitemapindex(body)))
}

/// `GET /sitemaps/{name}` (and `/api/sitemaps/{name}`) -> one child sitemap.
/// Dispatches on the filename so a single route covers `pages.xml`, `sets.xml`,
/// `cards-{n}.xml`, and `products-{n}.xml` (matchit-safe: one whole-segment param).
/// Any other name — including an out-of-range chunk — is a `404`.
pub async fn sitemap_child(
    State(state): State<AppState>,
    Path(name): Path<String>,
) -> Result<Response, AppError> {
    let base = &state.config.public_site_url;
    match name.as_str() {
        "pages.xml" => Ok(xml_response(urlset(pages_body(base)))),
        "sets.xml" => sets_sitemap(&state, base).await,
        other => {
            if let Some(n) = parse_chunk(other, "cards") {
                cards_sitemap(&state, base, n).await
            } else if let Some(n) = parse_chunk(other, "products") {
                products_sitemap(&state, base, n).await
            } else if let Some(n) = parse_chunk(other, "precons") {
                precons_sitemap(&state, base, n).await
            } else {
                Err(AppError::NotFound(format!("unknown sitemap '{name}'")))
            }
        }
    }
}

// ---------- Child sitemap bodies ----------

/// The evergreen landing pages (home, legal), the cards + sealed hubs, and each
/// game's card hub/browse, sealed set-tile landing, and flat sealed-product browse
/// views. Games are a static registry, so this needs no database.
fn pages_body(base: &str) -> String {
    let mut body = String::new();
    push_url(&mut body, &format!("{base}/"), None);
    push_url(&mut body, &format!("{base}/cards"), None);
    push_url(&mut body, &format!("{base}/sealed"), None);
    for game in catalog::GAMES {
        push_url(&mut body, &format!("{base}/cards/{}", game.id), None);
        push_url(&mut body, &format!("{base}/cards/{}/cards", game.id), None);
        push_url(&mut body, &format!("{base}/sealed/{}", game.id), None);
        // The flat all-products browse's new home (the sealed hub's `{game}` route
        // now fronts the set-tile landing instead).
        push_url(
            &mut body,
            &format!("{base}/sealed/{}/products", game.id),
            None,
        );
    }
    // Preconstructed decks: the all-games hub plus each game's set-tile landing and its
    // flat all-decks browse — the deck mirror of the `/cards` and `/sealed` entries above.
    // The per-set and per-deck pages are DB-backed, so they live in `sets.xml` and the
    // chunked `precons-{n}.xml` children respectively.
    push_url(&mut body, &format!("{base}/precons"), None);
    for game in catalog::GAMES {
        push_url(
            &mut body,
            &format!("{base}/decks/{}/precons", game.id),
            None,
        );
        push_url(
            &mut body,
            &format!("{base}/decks/{}/precons/all", game.id),
            None,
        );
    }
    push_url(&mut body, &format!("{base}/docs"), None);
    // The rules-keyword glossary: the game hub, each game's index, and one page per
    // keyword. Like the game registry above these come from a static Rust table
    // (`catalog::keywords`), so they need no query — and the per-keyword pages are the
    // URLs someone searching "tcglense vigilance" is meant to land on, so they have to
    // be advertised. A few hundred entries, comfortably inside `MAX_URLS_PER_SITEMAP`
    // alongside the pages above; the slugs are ASCII by construction, so they need no
    // escaping. No `<lastmod>`: the table only changes with a release, exactly like the
    // other entries here. A game with no curated glossary contributes its index only.
    push_url(&mut body, &format!("{base}/keywords"), None);
    for game in catalog::GAMES {
        push_url(&mut body, &format!("{base}/keywords/{}", game.id), None);
        for keyword in catalog::keywords::glossary(game.id) {
            push_url(
                &mut body,
                &format!("{base}/keywords/{}/{}", game.id, keyword.slug),
                None,
            );
        }
    }
    // The Comprehensive Rules (issue #761): the hub, each game with a rulebook, and its
    // nine sections — section level only, never one URL per rule or subrule (thousands of
    // thin pages; a section's page links its rules). Static like the glossary above (the
    // vendored, in-memory `catalog::rules`), so no query; section numbers are digits.
    push_url(&mut body, &format!("{base}/rules"), None);
    for game in catalog::GAMES {
        let Some(book) = catalog::rules::rulebook(game.id) else {
            continue;
        };
        push_url(&mut body, &format!("{base}/rules/{}", game.id), None);
        for section in book.contents() {
            push_url(
                &mut body,
                &format!("{base}/rules/{}/{}", game.id, section.number),
                None,
            );
        }
    }
    // The Tools section: the hub and each game's index. Both are public and indexable (the tools
    // themselves are per-user, so they stop here), and like the entries above they come from a
    // static registry rather than a query.
    push_url(&mut body, &format!("{base}/tools"), None);
    for game in catalog::GAMES {
        push_url(&mut body, &format!("{base}/tools/{}", game.id), None);
    }
    // The release calendar (issue #679): the all-games hub and each game's month view are
    // public, canonical pages whose whole point is being found by a "what's releasing"
    // search, so both are advertised; the entries themselves link to set / drop / precon /
    // product pages this sitemap already lists elsewhere.
    push_url(&mut body, &format!("{base}/releases"), None);
    for game in catalog::GAMES {
        push_url(&mut body, &format!("{base}/releases/{}", game.id), None);
    }
    // Market trends: the all-games hub and each game's catalog-wide price movement — public,
    // canonical pages (the view state rides the query string, never the path), so both levels
    // are advertised; the movers link to card / product / set pages listed elsewhere.
    push_url(&mut body, &format!("{base}/trends"), None);
    for game in catalog::GAMES {
        push_url(&mut body, &format!("{base}/trends/{}", game.id), None);
    }
    push_url(&mut body, &format!("{base}/terms"), None);
    push_url(&mut body, &format!("{base}/privacy"), None);
    body
}

/// Every card set's detail page, across all games, plus every sealed-catalog set that
/// actually holds products. Sets are bounded (hundreds to low thousands per game) and
/// the distinct sealed set codes are a small fraction of that, so both kinds
/// comfortably fit in one file, under [`MAX_URLS_PER_SITEMAP`]. `<lastmod>` is the
/// set's release date for the card-set URLs; for the sealed-catalog URLs it's the
/// *matching* card-set's release date when one resolves (a product's `set_code` may
/// have no `card_sets` row), else omitted. Only the three columns the URL needs are
/// selected from `card_sets`, and only the two (distinct) from `products`, so neither
/// table's full rows are materialised.
async fn sets_sitemap(state: &AppState, base: &str) -> Result<Response, AppError> {
    let rows: Vec<(String, String, Option<String>)> = CardSet::find()
        .select_only()
        .column(card_set::Column::Game)
        .column(card_set::Column::Code)
        .column(card_set::Column::ReleasedAt)
        .order_by_asc(card_set::Column::Id)
        .into_tuple()
        .all(&state.db)
        .await?;

    // A (game, code) -> release-date lookup built from the rows just fetched, so the
    // sealed-catalog set loop below can label its `<lastmod>` without a second
    // `card_sets` query.
    let released_by_set: HashMap<(String, String), Option<String>> = rows
        .iter()
        .map(|(game, code, released_at)| ((game.clone(), code.clone()), released_at.clone()))
        .collect();

    let mut body = String::new();
    for (game, code, released_at) in &rows {
        push_url(
            &mut body,
            &format!("{base}/cards/{game}/sets/{code}"),
            released_at.as_deref(),
        );
    }

    // Every distinct (game, set_code) that actually has sealed products — a bounded
    // extra query (a few hundred rows at most, even across every game). A blank
    // `set_code` (a TCGCSV group with no abbreviation) isn't a usable set page.
    let product_sets: Vec<(String, String)> = Product::find()
        .select_only()
        .column(product::Column::Game)
        .column(product::Column::SetCode)
        .distinct()
        .filter(product::Column::SetCode.ne(""))
        .order_by_asc(product::Column::Game)
        .order_by_asc(product::Column::SetCode)
        .into_tuple()
        .all(&state.db)
        .await?;
    for (game, code) in product_sets {
        let lastmod = released_by_set
            .get(&(game.clone(), code.clone()))
            .and_then(|v| v.as_deref());
        push_url(
            &mut body,
            &format!("{base}/sealed/{game}/sets/{code}"),
            lastmod,
        );
    }

    // And every distinct (game, set_code) that published a preconstructed deck — the
    // landing's click-through target. Same shape and same bounded cost as the sealed loop
    // above (~290 rows for MTG), reusing the same release-date lookup for `<lastmod>`.
    let precon_sets: Vec<(String, String)> = PreconDeck::find()
        .select_only()
        .column(precon_deck::Column::Game)
        .column(precon_deck::Column::SetCode)
        .distinct()
        .filter(precon_deck::Column::SetCode.ne(""))
        .order_by_asc(precon_deck::Column::Game)
        .order_by_asc(precon_deck::Column::SetCode)
        .into_tuple()
        .all(&state.db)
        .await?;
    for (game, code) in precon_sets {
        let lastmod = released_by_set
            .get(&(game.clone(), code.clone()))
            .and_then(|v| v.as_deref());
        push_url(
            &mut body,
            &format!("{base}/decks/{game}/precons/sets/{code}"),
            lastmod,
        );
    }

    Ok(xml_response(urlset(body)))
}

/// One chunk of card detail pages (`n` is 1-based). Cards are ordered by the stable
/// primary key so chunk boundaries stay put across requests. `<lastmod>` is the
/// card's release date. A chunk past the end (or any request when there are no
/// cards) is a `404` rather than an empty document, so a stale index entry reads as
/// a clear miss. Only the three columns the URL needs are selected.
///
/// The payload window is taken by **keyset** (seek), not `OFFSET`: a plain `OFFSET`
/// made the database scan and discard every row *before* the window while dragging the
/// wide, non-indexed columns through each one, so later chunks got slower and slower
/// (issue #334 — a card chunk taking >1.5 s in prod). Instead we resolve the chunk's
/// first primary key with a light id-only lookup ([`chunk_start_id`]) and range-scan
/// forward with `id >= start`, so the payload reads exactly its 5 000-row window with
/// no rows scanned and thrown away — the part that dominated the slow query.
async fn cards_sitemap(state: &AppState, base: &str, n: u64) -> Result<Response, AppError> {
    let Some(start_id) = chunk_start_id(&state.db, Card::find(), card::Column::Id, n).await? else {
        return Err(AppError::NotFound(format!(
            "sitemap card chunk {n} is out of range"
        )));
    };
    let rows: Vec<(String, String, Option<String>)> = Card::find()
        .select_only()
        .column(card::Column::Game)
        .column(card::Column::ExternalId)
        .column(card::Column::ReleasedAt)
        .filter(card::Column::Id.gte(start_id))
        .order_by_asc(card::Column::Id)
        .limit(MAX_URLS_PER_SITEMAP)
        .into_tuple()
        .all(&state.db)
        .await?;

    let mut body = String::new();
    for (game, external_id, released_at) in rows {
        push_url(
            &mut body,
            &format!("{base}/cards/{game}/cards/{external_id}"),
            released_at.as_deref(),
        );
    }
    Ok(xml_response(urlset(body)))
}

/// One chunk of sealed-product detail pages (`n` is 1-based) — `cards_sitemap`'s
/// twin over the `products` table (issue #294). Same stable keyset window and
/// 404-past-the-end behavior; the SPA's product route is `/sealed/{game}/{external_id}`.
async fn products_sitemap(state: &AppState, base: &str, n: u64) -> Result<Response, AppError> {
    let Some(start_id) = chunk_start_id(&state.db, Product::find(), product::Column::Id, n).await?
    else {
        return Err(AppError::NotFound(format!(
            "sitemap product chunk {n} is out of range"
        )));
    };
    let rows: Vec<(String, String, Option<String>)> = Product::find()
        .select_only()
        .column(product::Column::Game)
        .column(product::Column::ExternalId)
        .column(product::Column::ReleasedAt)
        .filter(product::Column::Id.gte(start_id))
        .order_by_asc(product::Column::Id)
        .limit(MAX_URLS_PER_SITEMAP)
        .into_tuple()
        .all(&state.db)
        .await?;

    let mut body = String::new();
    for (game, external_id, released_at) in rows {
        push_url(
            &mut body,
            &format!("{base}/sealed/{game}/{external_id}"),
            released_at.as_deref(),
        );
    }
    Ok(xml_response(urlset(body)))
}

/// One chunk of preconstructed-deck detail pages (`n` is 1-based), the same keyset-windowed
/// shape as [`cards_sitemap`] / [`products_sitemap`] — see [`chunk_start_id`] for why the
/// payload seeks rather than `OFFSET`s.
///
/// `<lastmod>` is the deck's own release date. A precon is addressed by its **slug**, not its
/// id (the tables are rebuilt wholesale each sync, so ids are re-minted while the slug is
/// stable) — which is exactly what makes these URLs safe to advertise to a crawler. Slugs are
/// ASCII by construction (`mtgjson::precons::slugify`), though `push_url` escapes regardless.
async fn precons_sitemap(state: &AppState, base: &str, n: u64) -> Result<Response, AppError> {
    let Some(start_id) =
        chunk_start_id(&state.db, PreconDeck::find(), precon_deck::Column::Id, n).await?
    else {
        return Err(AppError::NotFound(format!(
            "sitemap precon chunk {n} is out of range"
        )));
    };
    let rows: Vec<(String, String, Option<String>)> = PreconDeck::find()
        .select_only()
        .column(precon_deck::Column::Game)
        .column(precon_deck::Column::Slug)
        .column(precon_deck::Column::ReleasedAt)
        .filter(precon_deck::Column::Id.gte(start_id))
        .order_by_asc(precon_deck::Column::Id)
        .limit(MAX_URLS_PER_SITEMAP)
        .into_tuple()
        .all(&state.db)
        .await?;

    let mut body = String::new();
    for (game, slug, released_at) in rows {
        push_url(
            &mut body,
            &format!("{base}/decks/{game}/precons/{slug}"),
            released_at.as_deref(),
        );
    }
    Ok(xml_response(urlset(body)))
}

// ---------- Data helpers ----------

/// Pure chunk-count arithmetic, split out so it is unit-testable without a DB.
fn chunk_count(total: u64) -> u64 {
    total.div_ceil(MAX_URLS_PER_SITEMAP)
}

/// The primary key of the first row in chunk `n` (1-based), or `None` when the chunk
/// starts past the last row (an out-of-range chunk, which the caller turns into a
/// `404`). This is the seek anchor for the keyset windowing in `cards_sitemap` /
/// `products_sitemap`. It still uses `OFFSET`, so it is not free — but it selects only
/// the narrow `id` column (an index-only skip of PK tuples on Postgres; a rowid-only
/// walk on SQLite, where `id` is the rowid), far cheaper than the old payload `OFFSET`
/// that pulled the wide `game`/`external_id`/`released_at` row through every discarded
/// entry. The caller then range-scans forward from the returned id with no `OFFSET` at
/// all — that payload seek is the actual fix for issue #334.
async fn chunk_start_id<E>(
    db: &sea_orm::DatabaseConnection,
    query: sea_orm::Select<E>,
    id_col: <E as EntityTrait>::Column,
    n: u64,
) -> Result<Option<i32>, AppError>
where
    E: EntityTrait,
{
    // Saturating so an absurd chunk number can't overflow the offset; the lookup just
    // seeks past the end and returns None.
    let offset = n.saturating_sub(1).saturating_mul(MAX_URLS_PER_SITEMAP);
    let start_id: Option<i32> = query
        .select_only()
        .column(id_col)
        .order_by_asc(id_col)
        .offset(offset)
        .limit(1)
        .into_tuple()
        .one(db)
        .await?;
    Ok(start_id)
}

/// The most recent card-data sync completion across games, as an RFC 3339 string,
/// or `None` if nothing has finished importing yet. Used as the sitemaps'
/// `<lastmod>`. Ordered descending with an explicit `NULLS LAST` so the first row is
/// the greatest real `finished_at` if any — a no-op on SQLite (its DESC already parks
/// NULL last) and correct on Postgres (which otherwise puts NULLs first under DESC).
async fn latest_ingest_lastmod(
    db: &sea_orm::DatabaseConnection,
) -> Result<Option<String>, AppError> {
    let row = IngestState::find()
        .order_by_with_nulls(
            ingest_state::Column::FinishedAt,
            Order::Desc,
            NullOrdering::Last,
        )
        .one(db)
        .await?;
    Ok(row.and_then(|r| r.finished_at).map(|t| t.to_rfc3339()))
}

/// Parse a chunked child-sitemap filename (`<prefix>-<n>.xml`) into its 1-based
/// chunk number, or `None` if it isn't that shape (so the caller 404s). Rejects a
/// non-positive or non-numeric index.
fn parse_chunk(name: &str, prefix: &str) -> Option<u64> {
    name.strip_prefix(prefix)
        .and_then(|rest| rest.strip_prefix('-'))
        .and_then(|rest| rest.strip_suffix(".xml"))
        .and_then(|n| n.parse::<u64>().ok())
        .filter(|n| *n >= 1)
}

// ---------- XML building ----------

/// Wrap a sitemap document body with the XML prolog and a `<urlset>` element.
fn urlset(body: String) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n{body}</urlset>\n"
    )
}

/// Wrap a sitemap-index body with the XML prolog and a `<sitemapindex>` element.
fn sitemapindex(body: String) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <sitemapindex xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n{body}\
         </sitemapindex>\n"
    )
}

/// Append one `<url>` entry (optionally with `<lastmod>`) to a `<urlset>` body.
/// `loc` is a fully-formed absolute URL; `lastmod` a W3C-datetime / `YYYY-MM-DD`.
fn push_url(out: &mut String, loc: &str, lastmod: Option<&str>) {
    out.push_str("  <url><loc>");
    out.push_str(&xml_escape(loc));
    out.push_str("</loc>");
    if let Some(lastmod) = lastmod {
        out.push_str("<lastmod>");
        out.push_str(&xml_escape(lastmod));
        out.push_str("</lastmod>");
    }
    out.push_str("</url>\n");
}

/// Append one `<sitemap>` entry (optionally with `<lastmod>`) to a `<sitemapindex>`
/// body. `loc` is the absolute URL of a child sitemap file.
fn push_sitemap(out: &mut String, loc: &str, lastmod: Option<&str>) {
    out.push_str("  <sitemap><loc>");
    out.push_str(&xml_escape(loc));
    out.push_str("</loc>");
    if let Some(lastmod) = lastmod {
        out.push_str("<lastmod>");
        out.push_str(&xml_escape(lastmod));
        out.push_str("</lastmod>");
    }
    out.push_str("</sitemap>\n");
}

/// Escape the five XML predefined entities so a `<loc>`/`<lastmod>` value is always
/// well-formed. Game slugs, set codes and card ids (UUIDs) don't contain these
/// today, but escaping keeps the document valid regardless of what the data holds.
fn xml_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Build a sitemap HTTP response: the XML body with its content type and the long
/// [`SITEMAP_CACHE_CONTROL`] (preserved by the public cache layer).
fn xml_response(body: String) -> Response {
    (
        [
            (header::CONTENT_TYPE, SITEMAP_CONTENT_TYPE),
            (header::CACHE_CONTROL, SITEMAP_CACHE_CONTROL),
        ],
        body,
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunk_count_rounds_up_and_handles_empty() {
        assert_eq!(chunk_count(0), 0);
        assert_eq!(chunk_count(1), 1);
        assert_eq!(chunk_count(MAX_URLS_PER_SITEMAP), 1);
        assert_eq!(chunk_count(MAX_URLS_PER_SITEMAP + 1), 2);
        assert_eq!(chunk_count(MAX_URLS_PER_SITEMAP * 3), 3);
    }

    #[test]
    fn parse_chunk_accepts_valid_and_rejects_the_rest() {
        assert_eq!(parse_chunk("cards-1.xml", "cards"), Some(1));
        assert_eq!(parse_chunk("cards-42.xml", "cards"), Some(42));
        assert_eq!(parse_chunk("products-1.xml", "products"), Some(1));
        // Wrong prefix/suffix, non-numeric, zero, or the sibling filenames.
        assert_eq!(parse_chunk("cards-0.xml", "cards"), None);
        assert_eq!(parse_chunk("cards-.xml", "cards"), None);
        assert_eq!(parse_chunk("cards-1", "cards"), None);
        assert_eq!(parse_chunk("cards-1.json", "cards"), None);
        assert_eq!(parse_chunk("cards-abc.xml", "cards"), None);
        assert_eq!(parse_chunk("products-1.xml", "cards"), None);
        assert_eq!(parse_chunk("cards-1.xml", "products"), None);
        assert_eq!(parse_chunk("pages.xml", "cards"), None);
        assert_eq!(parse_chunk("sets.xml", "cards"), None);
    }

    #[test]
    fn xml_escape_escapes_the_five_entities() {
        assert_eq!(
            xml_escape("a&b<c>d\"e'f"),
            "a&amp;b&lt;c&gt;d&quot;e&apos;f"
        );
        assert_eq!(xml_escape("no-special-chars"), "no-special-chars");
    }

    #[test]
    fn push_url_emits_loc_with_optional_lastmod() {
        let mut out = String::new();
        push_url(&mut out, "https://x.test/cards/mtg", Some("2024-01-02"));
        assert_eq!(
            out,
            "  <url><loc>https://x.test/cards/mtg</loc><lastmod>2024-01-02</lastmod></url>\n"
        );

        let mut bare = String::new();
        push_url(&mut bare, "https://x.test/", None);
        assert_eq!(bare, "  <url><loc>https://x.test/</loc></url>\n");
    }

    #[test]
    fn pages_body_covers_static_and_every_game() {
        let body = pages_body("https://x.test");
        assert!(body.contains("<loc>https://x.test/</loc>"));
        assert!(body.contains("<loc>https://x.test/cards</loc>"));
        assert!(body.contains("<loc>https://x.test/sealed</loc>"));
        assert!(body.contains("<loc>https://x.test/docs</loc>"));
        assert!(body.contains("<loc>https://x.test/terms</loc>"));
        assert!(body.contains("<loc>https://x.test/privacy</loc>"));
        // Every registered game contributes a card hub + browse URL, a sealed
        // set-tile landing URL, and the flat sealed-product browse URL.
        for game in catalog::GAMES {
            assert!(body.contains(&format!("<loc>https://x.test/cards/{}</loc>", game.id)));
            assert!(body.contains(&format!(
                "<loc>https://x.test/cards/{}/cards</loc>",
                game.id
            )));
            assert!(body.contains(&format!("<loc>https://x.test/sealed/{}</loc>", game.id)));
            assert!(body.contains(&format!(
                "<loc>https://x.test/sealed/{}/products</loc>",
                game.id
            )));
        }
    }

    #[test]
    fn pages_body_covers_the_keyword_glossary() {
        let body = pages_body("https://x.test");
        assert!(body.contains("<loc>https://x.test/keywords</loc>"));
        // Every game's index, and every keyword's page under it — that's the whole point
        // of the section: a search for "tcglense vigilance" has to have a crawlable URL
        // to land on.
        for game in catalog::GAMES {
            assert!(body.contains(&format!("<loc>https://x.test/keywords/{}</loc>", game.id)));
            for keyword in catalog::keywords::glossary(game.id) {
                assert!(
                    body.contains(&format!(
                        "<loc>https://x.test/keywords/{}/{}</loc>",
                        game.id, keyword.slug
                    )),
                    "missing sitemap entry for {:?}",
                    keyword.name
                );
            }
        }
        assert!(body.contains("<loc>https://x.test/keywords/mtg/vigilance</loc>"));
    }

    #[test]
    fn pages_body_covers_the_rules_at_section_level_only() {
        let body = pages_body("https://x.test");
        assert!(body.contains("<loc>https://x.test/rules</loc>"));
        assert!(body.contains("<loc>https://x.test/rules/mtg</loc>"));
        // The nine sections, and nothing deeper: no rule, subrule or glossary page.
        for section in 1..=9 {
            assert!(
                body.contains(&format!("<loc>https://x.test/rules/mtg/{section}</loc>")),
                "missing section {section}"
            );
        }
        let rule_urls = body.matches("<loc>https://x.test/rules/mtg/").count();
        assert_eq!(rule_urls, 9, "section level only");
        assert!(!body.contains("/rules/mtg/702"));
        // A game without a vendored rulebook contributes nothing.
        for game in catalog::GAMES {
            if catalog::rules::rulebook(game.id).is_none() {
                assert!(
                    !body.contains(&format!("/rules/{}<", game.id)),
                    "{}",
                    game.id
                );
            }
        }
    }

    #[test]
    fn pages_body_covers_the_tools_section() {
        // The hub and each game's index are public landing pages with search-targeted titles,
        // so — like the glossary above — they have to be advertised to be findable at all.
        let body = pages_body("https://x.test");
        assert!(body.contains("<loc>https://x.test/tools</loc>"));
        for game in catalog::GAMES {
            assert!(
                body.contains(&format!("<loc>https://x.test/tools/{}</loc>", game.id)),
                "missing sitemap entry for {}'s tools",
                game.id
            );
        }
        // The tools themselves are per-user, so nothing below the index is listed.
        assert!(!body.contains("/tools/mtg/life"));
    }

    #[test]
    fn pages_body_covers_the_release_calendar() {
        // The hub and each game's calendar are public landing pages (no `requiresAuth`, a
        // canonical URL each); the per-entry links are set / drop / precon / product pages the
        // other children already list, so nothing below the game level is advertised here.
        let body = pages_body("https://x.test");
        assert!(body.contains("<loc>https://x.test/releases</loc>"));
        for game in catalog::GAMES {
            assert!(
                body.contains(&format!("<loc>https://x.test/releases/{}</loc>", game.id)),
                "missing release calendar for {}",
                game.id
            );
        }
    }

    #[test]
    fn pages_body_covers_the_market_trends() {
        // The hub and each game's trends page are public landing pages; the window and the
        // other view toggles are query parameters, so no variant of a page is listed.
        let body = pages_body("https://x.test");
        assert!(body.contains("<loc>https://x.test/trends</loc>"));
        for game in catalog::GAMES {
            assert!(
                body.contains(&format!("<loc>https://x.test/trends/{}</loc>", game.id)),
                "missing market trends for {}",
                game.id
            );
        }
        assert!(!body.contains("/trends/mtg?"));
    }

    #[test]
    fn pages_body_covers_the_preconstructed_deck_landings() {
        // Precons are public, indexable catalog data (the routes carry no `requiresAuth` and
        // every view sets a canonical URL), so the hub and each game's two landings have to be
        // advertised or 2 000+ canonical pages have no discovery path at all.
        let body = pages_body("https://x.test");
        assert!(body.contains("<loc>https://x.test/precons</loc>"));
        for game in catalog::GAMES {
            assert!(
                body.contains(&format!(
                    "<loc>https://x.test/decks/{}/precons</loc>",
                    game.id
                )),
                "missing precon landing for {}",
                game.id
            );
            assert!(
                body.contains(&format!(
                    "<loc>https://x.test/decks/{}/precons/all</loc>",
                    game.id
                )),
                "missing all-decks browse for {}",
                game.id
            );
        }
        // The per-set and per-deck pages are DB-backed and belong to sets.xml / precons-{n}.xml,
        // so this static body must not try to guess them.
        assert!(!body.contains("/precons/sets/"));
    }

    #[test]
    fn pages_body_stays_within_one_child_sitemap() {
        // The glossary is the only unbounded-ish contributor here; if it ever grows past
        // the per-file cap, `pages.xml` needs chunking like the cards/products sitemaps.
        let body = pages_body("https://x.test");
        let urls = body.matches("<loc>").count() as u64;
        assert!(
            urls < MAX_URLS_PER_SITEMAP,
            "pages.xml holds {urls} URLs, over the {MAX_URLS_PER_SITEMAP} cap"
        );
    }
}
