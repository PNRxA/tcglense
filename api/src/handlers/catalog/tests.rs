use super::image::{is_allowed_image_url, normalize_size};
use super::prices::PricePoint;
use super::*;
use crate::db::Dialect;
use crate::entities::card_price_history;
use crate::handlers::shared::pricing::{PriceRange, cutoff_date, downsample_rows};
use crate::scryfall::search::escape_like;
use chrono::NaiveDate;
use sea_orm::prelude::DateTimeUtc;

#[test]
fn normalize_size_allowlists() {
    assert_eq!(normalize_size(Some("png")), "png");
    assert_eq!(normalize_size(Some("art_crop")), "art_crop");
    assert_eq!(normalize_size(Some("../secret")), "normal");
    assert_eq!(normalize_size(None), "normal");
}

#[test]
fn price_point_maps_history_row() {
    let ts: DateTimeUtc = "2024-01-01T00:00:00Z".parse().unwrap();
    let m = card_price_history::Model {
        id: 1,
        game: "mtg".into(),
        card_id: 5,
        as_of_date: "2026-06-30".into(),
        price_usd: Some("1.23".into()),
        price_usd_foil: None,
        price_usd_etched: None,
        price_eur: Some("1.00".into()),
        price_tix: None,
        created_at: ts,
    };
    let p = PricePoint::from(m);
    assert_eq!(p.date, "2026-06-30");
    assert_eq!(p.usd.as_deref(), Some("1.23"));
    assert_eq!(p.usd_foil, None);
    assert_eq!(p.eur.as_deref(), Some("1.00"));
    assert_eq!(p.tix, None);
}

/// Build a history row for the downsample tests (only the id/date/usd matter).
fn hist(date: &str, usd: &str) -> card_price_history::Model {
    let ts: DateTimeUtc = "2024-01-01T00:00:00Z".parse().unwrap();
    card_price_history::Model {
        id: 0,
        game: "mtg".into(),
        card_id: 1,
        as_of_date: date.into(),
        price_usd: Some(usd.into()),
        price_usd_foil: None,
        price_usd_etched: None,
        price_eur: None,
        price_tix: None,
        created_at: ts,
    }
}

#[test]
fn price_range_parse_accepts_known_and_rejects_unknown() {
    assert_eq!(PriceRange::parse("7d").unwrap(), PriceRange::D7);
    assert_eq!(PriceRange::parse("30d").unwrap(), PriceRange::D30);
    assert_eq!(PriceRange::parse("1y").unwrap(), PriceRange::Y1);
    assert_eq!(PriceRange::parse("2y").unwrap(), PriceRange::Y2);
    assert_eq!(PriceRange::parse("3y").unwrap(), PriceRange::Y3);
    assert_eq!(PriceRange::parse("all").unwrap(), PriceRange::All);
    // Unknown / mis-cased / empty values are a 422, not a silent fallback.
    assert!(matches!(
        PriceRange::parse("7D"),
        Err(AppError::Validation(_))
    ));
    assert!(matches!(
        PriceRange::parse("week"),
        Err(AppError::Validation(_))
    ));
    assert!(matches!(
        PriceRange::parse(""),
        Err(AppError::Validation(_))
    ));
}

#[test]
fn cutoff_date_windows_relative_to_today() {
    let today = NaiveDate::from_ymd_opt(2026, 7, 1).unwrap();
    // Inclusive cutoff = today - window days (so `>= cutoff` keeps window+1 days).
    // Multi-year cutoffs account for the 2024 leap day (hence the -07-02 edges).
    assert_eq!(
        cutoff_date(today, PriceRange::D7).as_deref(),
        Some("2026-06-24")
    );
    assert_eq!(
        cutoff_date(today, PriceRange::D30).as_deref(),
        Some("2026-06-01")
    );
    assert_eq!(
        cutoff_date(today, PriceRange::Y1).as_deref(),
        Some("2025-07-01")
    );
    assert_eq!(
        cutoff_date(today, PriceRange::Y2).as_deref(),
        Some("2024-07-01")
    );
    assert_eq!(
        cutoff_date(today, PriceRange::Y3).as_deref(),
        Some("2023-07-02")
    );
    // "all" has no lower bound.
    assert_eq!(cutoff_date(today, PriceRange::All), None);
}

/// Downsample the card history rows, then map to points (the handler's pipeline).
fn downsample(rows: Vec<card_price_history::Model>, bucket_days: i64) -> Vec<PricePoint> {
    downsample_rows(rows, bucket_days, |r| r.as_of_date.as_str())
        .into_iter()
        .map(PricePoint::from)
        .collect()
}

#[test]
fn downsample_daily_is_passthrough() {
    let rows = vec![
        hist("2026-06-01", "1"),
        hist("2026-06-02", "2"),
        hist("2026-06-03", "3"),
    ];
    let out = downsample(rows, 1);
    let dates: Vec<_> = out.iter().map(|p| p.date.clone()).collect();
    assert_eq!(dates, vec!["2026-06-01", "2026-06-02", "2026-06-03"]);
}

#[test]
fn downsample_empty_input_is_empty() {
    assert!(downsample(Vec::new(), 7).is_empty());
}

#[test]
fn downsample_keeps_last_real_row_per_bucket() {
    // 15 consecutive days, weekly (7-day) buckets.
    let rows: Vec<_> = (1..=15)
        .map(|d| hist(&format!("2026-06-{d:02}"), &d.to_string()))
        .collect();
    let out = downsample(rows, 7);
    let dates: Vec<_> = out.iter().map(|p| p.date.clone()).collect();

    // Genuinely coarser than the 15 daily rows, but more than one bucket.
    assert!(out.len() > 1 && out.len() < 15, "got {} points", out.len());
    // The newest day is always retained, with its real (un-averaged) price.
    assert_eq!(dates.last().unwrap(), "2026-06-15");
    assert_eq!(out.last().unwrap().usd.as_deref(), Some("15"));
    // One representative per bucket -> strictly increasing real input dates.
    for w in dates.windows(2) {
        assert!(w[0] < w[1], "dates must be strictly increasing: {dates:?}");
    }
    let inputs: Vec<String> = (1..=15).map(|d| format!("2026-06-{d:02}")).collect();
    assert!(
        dates.iter().all(|d| inputs.contains(d)),
        "no synthesized dates"
    );
}

#[test]
fn escape_like_escapes_wildcards() {
    assert_eq!(escape_like("Sol Ring"), "Sol Ring");
    assert_eq!(escape_like("50%"), "50\\%");
    assert_eq!(escape_like("a_b"), "a\\_b");
    assert_eq!(escape_like("x\\y"), "x\\\\y");
}

#[test]
fn image_url_allowlist() {
    assert!(is_allowed_image_url(
        "https://cards.scryfall.io/normal/front/0/0/x.jpg"
    ));
    assert!(is_allowed_image_url("https://scryfall.io/x.png"));
    assert!(!is_allowed_image_url("http://cards.scryfall.io/x.jpg")); // not https
    assert!(!is_allowed_image_url("https://evil.example.com/x.jpg")); // wrong host
    assert!(!is_allowed_image_url("https://scryfall.io.evil.com/x.jpg")); // suffix trick
    assert!(!is_allowed_image_url("not a url"));
}

#[test]
fn image_error_maps_unavailable_to_404_not_500() {
    use crate::catalog::images::ImageError;
    use axum::http::StatusCode;
    use axum::response::IntoResponse;

    // The issue #214 fix: a provider "no image" (the TCGplayer CDN `403`s a product with
    // no art) is a 404 the SPA falls back on — never the 500 that spammed the logs and
    // re-fired on every single view.
    let unavailable = image_error_response(
        ImageError::Unavailable(StatusCode::FORBIDDEN),
        "product",
        "248193",
    );
    assert_eq!(unavailable.into_response().status(), StatusCode::NOT_FOUND);

    // A local cache disk write failure is still a genuine 500.
    let io = image_error_response(
        ImageError::Io(std::io::Error::other("disk full")),
        "product",
        "1",
    );
    assert_eq!(
        io.into_response().status(),
        StatusCode::INTERNAL_SERVER_ERROR
    );
}

fn params(sort: Option<&str>, dir: Option<&str>) -> ListParams {
    ListParams {
        page: None,
        page_size: None,
        q: None,
        include_related: None,
        sort: sort.map(str::to_string),
        dir: dir.map(str::to_string),
        name: None,
        drop: None,
        format: None,
        limit: None,
    }
}

#[test]
fn list_params_clamps_page_size() {
    let p = ListParams {
        page: Some(0),
        page_size: Some(9999),
        q: None,
        include_related: None,
        sort: None,
        dir: None,
        name: None,
        drop: None,
        format: None,
        limit: None,
    };
    assert_eq!(p.page_and_size(), (1, MAX_PAGE_SIZE));
    let d = ListParams {
        page: None,
        page_size: None,
        q: Some("  ".into()),
        include_related: None,
        sort: None,
        dir: None,
        name: None,
        drop: None,
        format: None,
        limit: None,
    };
    assert_eq!(d.page_and_size(), (1, DEFAULT_PAGE_SIZE));
    assert_eq!(d.search(), None);
}

#[test]
fn sort_spec_uses_endpoint_default_when_absent() {
    assert_eq!(
        params(None, None)
            .sort_spec_with(SortField::Number, None, None)
            .unwrap(),
        (SortField::Number, SortDir::Asc),
    );
    assert_eq!(
        params(None, None)
            .sort_spec_with(SortField::Name, None, None)
            .unwrap(),
        (SortField::Name, SortDir::Asc),
    );
    // Blank values are treated as absent (fall back to the default).
    assert_eq!(
        params(Some("  "), Some(""))
            .sort_spec_with(SortField::Name, None, None)
            .unwrap(),
        (SortField::Name, SortDir::Asc),
    );
}

#[test]
fn sort_spec_field_picks_natural_direction() {
    // A field with no explicit dir defaults to its natural direction.
    assert_eq!(
        params(Some("price"), None)
            .sort_spec_with(SortField::Name, None, None)
            .unwrap(),
        (SortField::Price, SortDir::Desc),
    );
    assert_eq!(
        params(Some("released"), None)
            .sort_spec_with(SortField::Name, None, None)
            .unwrap(),
        (SortField::Released, SortDir::Desc),
    );
    assert_eq!(
        params(Some("cmc"), None)
            .sort_spec_with(SortField::Name, None, None)
            .unwrap(),
        (SortField::Cmc, SortDir::Asc),
    );
    // An explicit dir overrides the natural one; aliases resolve.
    assert_eq!(
        params(Some("collector"), Some("desc"))
            .sort_spec_with(SortField::Name, None, None)
            .unwrap(),
        (SortField::Number, SortDir::Desc),
    );
    assert_eq!(
        params(Some("mv"), Some("asc"))
            .sort_spec_with(SortField::Name, None, None)
            .unwrap(),
        (SortField::Cmc, SortDir::Asc),
    );
}

#[test]
fn sort_spec_rejects_unknown_values() {
    assert!(matches!(
        params(Some("nonsense"), None).sort_spec_with(SortField::Name, None, None),
        Err(AppError::Validation(_)),
    ));
    assert!(matches!(
        params(None, Some("sideways")).sort_spec_with(SortField::Name, None, None),
        Err(AppError::Validation(_)),
    ));
}

#[test]
fn sort_spec_precedence_url_over_directive_over_default() {
    // An in-query order:/direction: directive fills the gap when the URL params
    // are absent.
    assert_eq!(
        params(None, None)
            .sort_spec_with(
                SortField::Name,
                Some(SortField::Edhrec),
                Some(SortDir::Desc)
            )
            .unwrap(),
        (SortField::Edhrec, SortDir::Desc),
    );
    // An explicit URL sort wins over the in-query directive.
    assert_eq!(
        params(Some("cmc"), None)
            .sort_spec_with(SortField::Name, Some(SortField::Edhrec), None)
            .unwrap(),
        (SortField::Cmc, SortDir::Asc),
    );
}

/// `unique:cards` groups by `oracle_id`, so the paginator counts distinct cards
/// (not printings) and a page holds one row per group — proving SeaORM's
/// `num_items()` counts groups over a grouped query.
#[tokio::test]
async fn unique_cards_groups_by_oracle_id() {
    use crate::handlers::shared::apply_card_sort;
    use sea_orm::{ActiveModelTrait, PaginatorTrait, Set};

    let db = crate::test_support::migrated_memory_db().await;
    let ts: DateTimeUtc = "2024-01-01T00:00:00Z".parse().unwrap();
    // Two printings share oracle o1; one is o2; one has no oracle id.
    for (i, (name, oracle)) in [
        ("A1", Some("o1")),
        ("A2", Some("o1")),
        ("B", Some("o2")),
        ("C", None),
    ]
    .iter()
    .enumerate()
    {
        card::ActiveModel {
            game: Set("mtg".into()),
            external_id: Set(format!("ext-{i}")),
            name: Set((*name).into()),
            set_code: Set("tst".into()),
            set_name: Set("TST".into()),
            collector_number: Set(i.to_string()),
            lang: Set("en".into()),
            oracle_id: Set(oracle.map(str::to_owned)),
            digital: Set(false),
            created_at: Set(ts),
            updated_at: Set(ts),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();
    }

    let base = || Card::find().filter(card::Column::Game.eq("mtg"));
    assert_eq!(base().all(&db).await.unwrap().len(), 4, "4 printings total");
    // unique:cards collapses the two o1 printings; the null-oracle card stays
    // distinct (grouped on '#'||id). So o1 + o2 + C = 3.
    let grouped = apply_unique(
        base(),
        Some(crate::scryfall::search::UniqueMode::Cards),
        Dialect::Sqlite,
    );
    let paginator = apply_card_sort(
        grouped,
        SortField::Name,
        SortDir::Asc,
        false,
        Dialect::Sqlite,
    )
    .paginate(&db, 60);
    assert_eq!(paginator.num_items().await.unwrap(), 3, "distinct cards");
    assert_eq!(
        paginator.fetch_page(0).await.unwrap().len(),
        3,
        "one row per group"
    );
}

/// A minimal, insertable card row whose only meaningful fields for these tests
/// are its id and the two USD price columns.
fn test_card(id: i32, usd: Option<&str>, usd_foil: Option<&str>) -> card::Model {
    card::Model {
        price_usd: usd.map(str::to_string),
        price_usd_foil: usd_foil.map(str::to_string),
        ..crate::test_support::card_model(id)
    }
}

/// A card row whose printing-identity fields (oracle id, set, release date)
/// are what `prints_query` filters and orders on; everything else reuses the
/// minimal `test_card` shape.
fn print_card(
    id: i32,
    oracle_id: Option<&str>,
    set_code: &str,
    released: Option<&str>,
) -> card::Model {
    card::Model {
        oracle_id: oracle_id.map(str::to_string),
        set_code: set_code.into(),
        set_name: set_code.to_uppercase(),
        released_at: released.map(str::to_string),
        ..test_card(id, None, None)
    }
}

/// `prints_query` returns every other printing sharing the card's oracle id,
/// newest released first, and excludes the card itself, other oracle ids, and
/// cards with no oracle id.
#[tokio::test]
async fn prints_query_returns_other_printings_newest_first() {
    use sea_orm::{ActiveModelTrait, IntoActiveModel};

    let db = crate::test_support::migrated_memory_db().await;

    // Three printings of oracle "o-1" across three sets/dates, one unrelated
    // oracle, and one card with no oracle id at all.
    for c in [
        print_card(1, Some("o-1"), "aaa", Some("2020-01-01")),
        print_card(2, Some("o-1"), "bbb", Some("2022-01-01")),
        print_card(3, Some("o-1"), "ccc", Some("2024-01-01")),
        print_card(4, Some("o-2"), "ddd", Some("2024-06-01")),
        print_card(5, None, "eee", Some("2024-06-01")),
    ] {
        c.into_active_model()
            .insert(&db)
            .await
            .expect("insert card");
    }

    let ids = |rows: Vec<card::Model>| rows.iter().map(|r| r.id).collect::<Vec<_>>();

    // Other "o-1" printings of card 2, newest first: ccc(2024) then aaa(2020).
    // The unrelated oracle (4) and the null-oracle card (5) are excluded.
    let rows = prints_query("mtg", "o-1", 2).all(&db).await.expect("query");
    assert_eq!(ids(rows), vec![3, 1]);

    // An oracle with only the one printing (itself) has no other printings.
    let none = prints_query("mtg", "o-2", 4).all(&db).await.expect("query");
    assert!(none.is_empty());
}

/// `catalog_cards` — the base every card listing builds from — keeps a foil-★ variant that
/// has been folded onto its nonfoil base out of the grid, while leaving every star the
/// pairing rule deliberately spares. `prints_query` rides the same seam, so the folded star
/// isn't offered as an "other printing" of the card it *is*.
#[tokio::test]
async fn catalog_listings_fold_a_foil_star_onto_its_nonfoil_base() {
    use sea_orm::{ActiveModelTrait, IntoActiveModel};

    let db = crate::test_support::migrated_memory_db().await;
    for (id, cn, finishes, oracle) in [
        (1, "1587", "nonfoil", "ora-shelter"),
        (2, "1587★", "foil", "ora-shelter"),
        // An orphan `…★` promo: no base sibling, so it is a printing in its own right.
        (3, "796★", "foil", "ora-vault"),
        // A reprint of the folded card in another set, so `prints_query` has something
        // to return that isn't the star.
        (4, "12", "nonfoil,foil", "ora-shelter"),
    ] {
        card::Model {
            external_id: format!("ext-{id}"),
            set_code: if id == 4 { "who".into() } else { "sld".into() },
            collector_number: cn.into(),
            finishes: Some(finishes.into()),
            oracle_id: Some(oracle.into()),
            ..crate::test_support::card_model(id)
        }
        .into_active_model()
        .insert(&db)
        .await
        .expect("insert card");
    }
    // The fold is decided once by the sync-tick pass and persisted, so a fixture has to run
    // it — exactly as a real catalog does before any listing is served.
    crate::scryfall::refresh_foil_variant_folds(&db, "mtg")
        .await
        .expect("fold pass");

    let numbers = |rows: Vec<card::Model>| {
        let mut v: Vec<String> = rows.into_iter().map(|c| c.collector_number).collect();
        v.sort();
        v
    };

    assert_eq!(
        numbers(catalog_cards("mtg").all(&db).await.expect("listing")),
        ["12", "1587", "796★"],
        "the folded star is out; the orphan star and the foilable reprint stay"
    );
    assert_eq!(
        numbers(
            prints_query("mtg", "ora-shelter", 1)
                .all(&db)
                .await
                .expect("prints")
        ),
        ["12"],
        "the star is not an `other printing` of the base it was folded onto"
    );

    // `unique:` re-runs the whole filtered query as a grouping key (an IN-subquery on
    // Postgres), so the fold must be idempotent under it — the two `ora-shelter` printings
    // collapse to one, and the orphan star stays its own card.
    let grouped = apply_unique(
        catalog_cards("mtg"),
        Some(crate::scryfall::search::UniqueMode::Cards),
        Dialect::Sqlite,
    );
    assert_eq!(grouped.all(&db).await.expect("grouped").len(), 2);
}

#[test]
fn exact_name_trims_and_blank_is_none() {
    let p = ListParams {
        name: Some("  Lightning Bolt ".into()),
        ..params(None, None)
    };
    assert_eq!(p.exact_name(), Some("Lightning Bolt"));
    let blank = ListParams {
        name: Some("   ".into()),
        ..params(None, None)
    };
    assert_eq!(blank.exact_name(), None);
    assert_eq!(params(None, None).exact_name(), None);
}

/// A card row with a specific name/set, reusing the minimal `test_card` shape for
/// every other column.
fn named_card(id: i32, name: &str, set_code: &str) -> card::Model {
    card::Model {
        name: name.to_string(),
        set_code: set_code.into(),
        set_name: set_code.to_uppercase(),
        ..test_card(id, None, None)
    }
}

/// `name_suggestions_query` returns distinct names containing the term (a reprint's
/// two printings collapse to one suggestion), surfaces prefix matches first, is
/// case-insensitive, and honours the limit.
#[tokio::test]
async fn name_suggestions_are_distinct_prefix_first_and_capped() {
    use sea_orm::{ActiveModelTrait, IntoActiveModel};

    let db = crate::test_support::migrated_memory_db().await;
    for c in [
        named_card(1, "Lightning Bolt", "aaa"),
        named_card(2, "Lightning Bolt", "bbb"), // reprint: same name, second printing
        named_card(3, "Bolt", "aaa"),
        named_card(4, "Bolt Catcher", "aaa"),
        named_card(5, "Sol Ring", "aaa"), // no "bolt" -> never suggested
    ] {
        c.into_active_model()
            .insert(&db)
            .await
            .expect("insert card");
    }

    // Substring match, deduplicated ("Lightning Bolt" once despite two printings),
    // prefix matches ("Bolt", "Bolt Catcher") ahead of the mid-string one, each
    // group alphabetical.
    let got = name_suggestions_query("mtg", "bolt", 10, Dialect::Sqlite)
        .into_tuple::<String>()
        .all(&db)
        .await
        .expect("query");
    assert_eq!(
        got,
        vec![
            "Bolt".to_string(),
            "Bolt Catcher".to_string(),
            "Lightning Bolt".to_string(),
        ],
    );

    // Case-insensitive (SQLite's ASCII LIKE), same three distinct names.
    let upper = name_suggestions_query("mtg", "BOLT", 10, Dialect::Sqlite)
        .into_tuple::<String>()
        .all(&db)
        .await
        .expect("query");
    assert_eq!(upper.len(), 3);

    // The limit caps the suggestion count, keeping the prefix-first pair.
    let capped = name_suggestions_query("mtg", "bolt", 2, Dialect::Sqlite)
        .into_tuple::<String>()
        .all(&db)
        .await
        .expect("query");
    assert_eq!(capped, vec!["Bolt".to_string(), "Bolt Catcher".to_string()]);

    // A term nothing matches yields no suggestions.
    let none = name_suggestions_query("mtg", "zzz", 10, Dialect::Sqlite)
        .into_tuple::<String>()
        .all(&db)
        .await
        .expect("query");
    assert!(none.is_empty());
}

/// Both LIKE sides (the contains filter and the starts-with rank) compile to
/// `LOWER(COALESCE(name, ''))` with the `''` inline — the exact expression
/// `m..027`'s `idx_cards_name_trgm` is built on. A drift back to a bare
/// `LOWER(name)` (or a bound `''`) silently un-indexes the autocomplete on
/// Postgres, so pin the compiled shape.
#[test]
fn name_suggestions_compile_the_trgm_indexed_expression() {
    let s = name_suggestions_query("mtg", "bolt", 10, Dialect::Postgres)
        .build(sea_orm::DbBackend::Postgres)
        .to_string();
    assert_eq!(
        s.matches("LOWER(COALESCE(name, '')) LIKE").count(),
        2,
        "{s}"
    );
    assert!(!s.contains("LOWER(\"cards\".\"name\")"), "{s}");
}

/// The universal search's card leg is the *other* per-keystroke name read and rides the same
/// `m..027` expression index. A drift to the typed `every_word_matches` form compiles, is
/// byte-identical on SQLite (so `security_tests::universal_search` stays green), and silently
/// un-indexes the homepage box on Postgres — where `fold_by_name_ranked` then evaluates the
/// un-indexed filter twice. Pin the compiled shape.
#[test]
fn card_name_search_compiles_the_trgm_indexed_expression() {
    let no_sets = std::collections::HashMap::new();
    let s = card_name_search_query("mtg", "sol ring", 6, Dialect::Postgres, &no_sets)
        .expect("query")
        .build(sea_orm::DbBackend::Postgres)
        .to_string();
    // One indexed leaf per word in the outer WHERE, and `fold_by_name_ranked`'s Postgres arm
    // repeats the whole filter inside its MIN(id) subquery — so four, never zero. With no
    // set named there is no name-alone rank in the ORDER BY either: the plain name rule.
    assert_eq!(
        s.matches("LOWER(COALESCE(name, '')) LIKE").count(),
        4,
        "{s}"
    );
    // The only typed-column LIKEs are the ORDER BY's `leading_words_rank` (prefix patterns);
    // a *contains* leaf on the typed column is exactly what the drift would add.
    assert!(!s.contains("LOWER(\"cards\".\"name\") LIKE '%"), "{s}");
    assert!(s.contains("ORDER BY"), "{s}");
    // With no set named, nothing joins the set column and no collector-number arm exists
    // (both columns are still *selected*, as every card column is, so look at the filter).
    let filter = &s[s.find(" WHERE ").expect("a WHERE clause")..];
    assert!(!filter.contains("\"set_code\" IN"), "{filter}");
    assert!(!filter.contains("collector_number"), "{filter}");
    assert!(
        !filter.contains("CASE WHEN ((LOWER(COALESCE"),
        "no name-alone rank: {filter}"
    );
}

/// The set half of the card leg (issue #709) reaches SQL as a bound `set_code IN (…)` list
/// resolved in Rust — never a `LIKE` on `cards.set_name` or a subquery, either of which
/// would take the per-keystroke read off the index and onto the `cards` heap — and the
/// collector-number arm compares the **raw** column inside that list, so `m..024`'s
/// composite index seeks it; a `LOWER(collector_number)` would be a heap recheck over
/// every card of every named set.
#[test]
fn card_name_search_resolves_set_words_to_an_indexed_code_list() {
    let sets = std::collections::HashMap::from([
        ("cmr".to_string(), "Commander Legends".to_string()),
        ("leg".to_string(), "Legends".to_string()),
        ("blb".to_string(), "Bloomburrow".to_string()),
    ]);
    let stmt = card_name_search_query("mtg", "sol ring legends", 6, Dialect::Postgres, &sets)
        .expect("query")
        .build(sea_orm::DbBackend::Postgres);
    let s = stmt.to_string();
    // Only the word that names a set gets the `IN` half (once in the outer WHERE, once in
    // the fold's subquery); `sol` and `ring` name no set and stay pure name leaves. The
    // codes are bound values, never spliced text, and only the sets a word names are
    // bound: Bloomburrow names no word.
    let filter = &s[s.find(" WHERE ").expect("a WHERE clause")..];
    assert_eq!(
        filter.matches("\"cards\".\"set_code\" IN ($").count(),
        2,
        "{filter}"
    );
    let bound = format!("{:?}", stmt.values);
    assert!(
        bound.contains("\"cmr\"") && bound.contains("\"leg\""),
        "{bound}"
    );
    assert!(
        !bound.contains("\"blb\""),
        "Bloomburrow names no word: {bound}"
    );
    // The filter never touches the un-indexed `set_name` column (it is only *selected*, as
    // every card column is), never joins `card_sets`, and — no word carrying a digit — has
    // no collector-number arm.
    assert!(!filter.contains("set_name"), "{filter}");
    assert!(!filter.contains("card_sets"), "{filter}");
    assert!(!filter.contains("collector_number"), "{filter}");
    // Name-alone matches lead: the rank is the first ORDER BY key.
    let order = &s[s.find("ORDER BY").expect("ORDER BY")..];
    assert!(
        order.starts_with("ORDER BY (CASE WHEN ((LOWER(COALESCE(name, ''))"),
        "{order}"
    );

    // A digit word gets the number arm: raw column, inside the named-set list, once per
    // copy of the filter.
    let stmt = card_name_search_query("mtg", "cmr 129", 6, Dialect::Postgres, &sets)
        .expect("query")
        .build(sea_orm::DbBackend::Postgres);
    let s = stmt.to_string();
    let filter = &s[s.find(" WHERE ").expect("a WHERE clause")..];
    assert_eq!(
        filter
            .matches("\"cards\".\"collector_number\" IN ($")
            .count(),
        2,
        "{filter}"
    );
    assert!(
        !filter.contains("LOWER(\"cards\".\"collector_number\")"),
        "{filter}"
    );
    assert!(
        !filter.contains("OR \"cards\".\"collector_number\""),
        "a number arm sits inside a set-scoped AND, never as a bare OR arm: {filter}"
    );

    // A term that names a set is the plain name rule: no set or number arm at all.
    let stmt = card_name_search_query("mtg", "commander legends", 6, Dialect::Postgres, &sets)
        .expect("query")
        .build(sea_orm::DbBackend::Postgres);
    let s = stmt.to_string();
    let filter = &s[s.find(" WHERE ").expect("a WHERE clause")..];
    assert!(!filter.contains("set_code"), "{filter}");
    assert!(!filter.contains("collector_number"), "{filter}");
}

/// The card leg's Postgres fold pushes the ranking **into** the grouped subquery: `MIN(id)`
/// per name, `ORDER BY` the same keys, `LIMIT` the same cap — so it groups and ranks names
/// once and keeps `limit` of them, instead of probing the primary key once per matching name
/// (111k buffers for `a` on the real catalog). Row-for-row equivalence with the unpushed
/// shape is `rewrite_equivalence_tests` (SQLite) / `integration_pg` (Postgres).
#[test]
fn card_name_search_pushes_the_ranking_into_the_fold_on_postgres() {
    let sets =
        std::collections::HashMap::from([("cmr".to_string(), "Commander Legends".to_string())]);
    let s = card_name_search_query("mtg", "sol ring cmr", 7, Dialect::Postgres, &sets)
        .expect("query")
        .build(sea_orm::DbBackend::Postgres)
        .to_string();
    let inner_start = s
        .find("IN (SELECT MIN(\"cards\".\"id\")")
        .expect("the fold");
    let inner = &s[inner_start..];
    let inner_order = inner.find("GROUP BY \"cards\".\"name\" ORDER BY (CASE WHEN");
    assert!(inner_order.is_some(), "rank pushed into the fold: {s}");
    assert!(inner.contains("\"cards\".\"name\" ASC LIMIT $"), "{s}");
    // …and the outer query keeps the same keys plus the id tie-break and cap.
    let outer = &s[s.rfind(") ORDER BY ").expect("outer order")..];
    assert!(outer.starts_with(") ORDER BY (CASE WHEN"), "{outer}");
    assert!(
        outer.contains("\"cards\".\"name\" ASC, \"cards\".\"id\" ASC LIMIT $"),
        "{outer}"
    );
    // No `COALESCE(name, '#'||id)` group key: `name` is NOT NULL.
    assert!(!s.contains("'#'"), "{s}");
    // SQLite keeps its historical shape: a `GROUP BY` on the outer query.
    let lite = card_name_search_query("mtg", "sol ring cmr", 7, Dialect::Sqlite, &sets)
        .expect("query")
        .build(sea_orm::DbBackend::Sqlite)
        .to_string();
    assert!(
        lite.contains("GROUP BY COALESCE(cards.name, '#' || cards.id)"),
        "{lite}"
    );
    assert!(!lite.contains("MIN("), "{lite}");
}

/// The worst term a caller can build, rendered as the **real** Postgres statement (filter and
/// ranking twice: the outer query and the pushed-down fold), stays under both backends' bind
/// limits — the arithmetic twin is `shared::search`'s
/// `the_worst_case_term_stays_under_the_bind_limits`.
#[test]
fn card_name_search_worst_case_statement_stays_under_the_bind_limits() {
    use crate::handlers::shared::search::{
        MAX_NAME_SEARCH_WORDS, MAX_NUMBER_WORDS, MAX_SET_CODES_PER_WORD,
    };
    let words: Vec<String> = (0..MAX_NAME_SEARCH_WORDS - MAX_NUMBER_WORDS)
        .map(|i| format!("w{i:02}"))
        .chain((0..MAX_NUMBER_WORDS).map(|i| format!("{i}00")))
        .collect();
    let term = words.join(" ");
    // Every set name carries every name word (so each names every set) but not the digit
    // words — so the term doesn't name a set (the plain-name gate) and both digit words get
    // the number arm over the whole list.
    let name_words = words[..MAX_NAME_SEARCH_WORDS - MAX_NUMBER_WORDS].join(" ");
    let sets: std::collections::HashMap<String, String> = (0..MAX_SET_CODES_PER_WORD)
        .map(|i| {
            let tag: String = [b'a' + (i / 26) as u8, b'a' + (i % 26) as u8]
                .iter()
                .map(|b| *b as char)
                .collect();
            (format!("s{i:04}"), format!("Set {tag} {name_words}"))
        })
        .collect();
    assert!(!crate::handlers::shared::term_names_a_set(&term, &sets));
    let count = |dialect: Dialect, backend: sea_orm::DbBackend| {
        card_name_search_query("mtg", &term, 7, dialect, &sets)
            .expect("query")
            .build(backend)
            .values
            .map_or(0, |v| v.0.len())
    };
    let pg = count(Dialect::Postgres, sea_orm::DbBackend::Postgres);
    let lite = count(Dialect::Sqlite, sea_orm::DbBackend::Sqlite);
    assert!(
        pg > 4 * MAX_SET_CODES_PER_WORD,
        "the worst case is wide: {pg}"
    );
    assert!(pg < 65_535, "{pg}");
    assert!(lite < 32_766, "{lite}");
}

/// The Postgres `unique:` fold is `MIN(id)` per **non-NULL** key `OR key IS NULL` — the shape
/// Postgres plans as a hashed SubPlan (one subquery pass, a hash probe per row). The
/// `GROUP BY COALESCE(key, '#'||id)` semi-join it replaced always became a nested loop of
/// primary-key probes (no statistics on `MIN(id)`; 139k/183k buffers for
/// `unique:cards`/`unique:art`). SQLite keeps its `GROUP BY`.
#[test]
fn unique_fold_renders_the_hashed_subplan_shape_on_postgres() {
    use crate::scryfall::search::UniqueMode;
    for (mode, col) in [
        (UniqueMode::Cards, "oracle_id"),
        (UniqueMode::Art, "illustration_id"),
    ] {
        let s = apply_unique(catalog_cards("mtg"), Some(mode), Dialect::Postgres)
            .build(sea_orm::DbBackend::Postgres)
            .to_string();
        assert!(
            s.contains(&format!(
                "\"cards\".\"{col}\" IS NOT NULL GROUP BY \"cards\".\"{col}\") \
                 OR \"cards\".\"{col}\" IS NULL)"
            )),
            "{s}"
        );
        assert!(
            s.contains("(\"cards\".\"id\" IN (SELECT MIN(\"cards\".\"id\")"),
            "{s}"
        );
        assert!(!s.contains("'#'"), "{s}");
        let lite = apply_unique(catalog_cards("mtg"), Some(mode), Dialect::Sqlite)
            .build(sea_orm::DbBackend::Sqlite)
            .to_string();
        assert!(
            lite.contains(&format!("GROUP BY COALESCE(cards.{col}, '#' || cards.id)")),
            "{lite}"
        );
    }
}

/// A collector number beside a word that is exactly a set code sits in that set only:
/// `tla 129`'s number arm binds `tla`, never `otj`, whose name ("Ou*tla*ws of Thunder
/// Junction") merely contains the word — though the `tla` word's own arm still binds it.
#[test]
fn card_name_search_binds_the_number_to_only_the_set_an_exact_code_word_names() {
    let sets = std::collections::HashMap::from([
        ("tla".to_string(), "Avatar: The Last Airbender".to_string()),
        ("otj".to_string(), "Outlaws of Thunder Junction".to_string()),
    ]);
    // The sets the collector-number arm binds: the `$n` list right before
    // `AND "cards"."collector_number" IN (`, read back out of the bound values.
    let number_arm_sets = |term: &str| -> Vec<String> {
        let stmt = card_name_search_query("mtg", term, 6, Dialect::Postgres, &sets)
            .expect("query")
            .build(sea_orm::DbBackend::Postgres);
        let marker = ") AND \"cards\".\"collector_number\" IN (";
        let at = stmt.sql.find(marker).expect("a number arm");
        let open = stmt.sql[..at].rfind('(').expect("the set list");
        stmt.sql[open + 1..at]
            .split(", ")
            .map(|p| {
                let i: usize = p.trim_start_matches('$').parse().expect("placeholder");
                format!("{:?}", stmt.values.as_ref().expect("binds").0[i - 1])
            })
            .collect()
    };
    let tla = number_arm_sets("tla 129");
    assert_eq!(tla.len(), 1, "{tla:?}");
    assert!(tla[0].contains("\"tla\""), "{tla:?}");
    // The name substring rule still reaches it for a word that is no code.
    let thunder = number_arm_sets("thunder 129");
    assert_eq!(thunder.len(), 1, "{thunder:?}");
    assert!(thunder[0].contains("\"otj\""), "{thunder:?}");
    // The `tla` word's own arm still binds Ou*tla*ws, which carries it in its name.
    let stmt = card_name_search_query("mtg", "tla 129", 6, Dialect::Postgres, &sets)
        .expect("query")
        .build(sea_orm::DbBackend::Postgres);
    let bound = format!("{:?}", stmt.values);
    assert!(bound.contains("\"otj\""), "{bound}");
}

#[test]
fn drop_page_and_size_clamps() {
    let p = ListParams {
        page: Some(0),
        page_size: Some(9999),
        q: None,
        include_related: None,
        sort: None,
        dir: None,
        name: None,
        drop: None,
        format: None,
        limit: None,
    };
    assert_eq!(p.drop_page_and_size(), (1, MAX_DROP_PAGE_SIZE));
    let d = ListParams {
        page: None,
        page_size: None,
        q: None,
        include_related: None,
        sort: None,
        dir: None,
        name: None,
        drop: None,
        format: None,
        limit: None,
    };
    assert_eq!(d.drop_page_and_size(), (1, DEFAULT_DROP_PAGE_SIZE));
}

/// `size=png` falls back to the `large` rendition (and says so in its `Content-Type`) when
/// the card has no PNG or the provider refused it; any other size never falls back.
mod png_fallback {
    use axum::body::to_bytes;
    use axum::extract::State;
    use axum::http::{StatusCode, header};
    use sea_orm::{ActiveModelTrait, ActiveValue::Set, EntityTrait};

    use super::super::image::{PNG_FALLBACK_CACHE_CONTROL, card_image};
    use super::super::{IMAGE_CACHE_CONTROL, ImageParams};
    use crate::entities::card;
    use crate::extract::{Path, Query};
    use crate::state::AppState;

    const LARGE: &str = "https://cards.scryfall.io/display/front/a/b/ext-png.webp?1";
    const PNG: &str = "https://cards.scryfall.io/png/front/a/b/ext-png.png?1";

    /// State over a temp data dir whose disk cache already holds the card's `large` WebP.
    /// The image client is routed through an unreachable proxy, so any real upstream
    /// request fails as a transient `Http` error (→ 502, which never falls back): a test
    /// that gets a 200 provably made no network call.
    async fn setup(image_png: Option<&str>) -> (AppState, std::path::PathBuf) {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let data_dir =
            std::env::temp_dir().join(format!("tcglense-png-fallback-{}-{n}", std::process::id()));
        let large_dir = data_dir.join("images").join("mtg").join("large");
        std::fs::create_dir_all(&large_dir).expect("create cache dir");
        std::fs::write(large_dir.join("ext-png.webp"), b"LARGE-WEBP").expect("seed large");

        let db = crate::test_support::migrated_memory_db().await;
        let id = crate::test_support::insert_card(&db, "ext-png").await;
        let mut row: card::ActiveModel = card::Entity::find_by_id(id)
            .one(&db)
            .await
            .expect("load")
            .expect("card")
            .into();
        row.image_large = Set(Some(LARGE.to_string()));
        row.image_png = Set(image_png.map(str::to_string));
        row.update(&db).await.expect("update card");

        let config = crate::config::Config {
            data_dir: data_dir.clone(),
            ..crate::test_support::test_config()
        };
        let offline = reqwest::Client::builder()
            .no_proxy()
            .proxy(reqwest::Proxy::all("http://127.0.0.1:1").expect("proxy url"))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("offline client");
        let state =
            AppState::new(config, db, reqwest::Client::new(), offline, None).expect("state");
        (state, data_dir)
    }

    /// `(Content-Type, Cache-Control, body)` of a successful response, else its status.
    async fn request(
        state: &AppState,
        size: &str,
    ) -> Result<(String, String, Vec<u8>), StatusCode> {
        let response = card_image(
            State(state.clone()),
            Path(("mtg".to_string(), "ext-png".to_string())),
            Query(ImageParams {
                size: Some(size.to_string()),
                face: None,
            }),
        )
        .await
        .map_err(|err| axum::response::IntoResponse::into_response(err).status())?;
        let header_value = |name| {
            response.headers()[name]
                .to_str()
                .expect("header")
                .to_string()
        };
        let content_type = header_value(header::CONTENT_TYPE);
        let cache_control = header_value(header::CACHE_CONTROL);
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body");
        Ok((content_type, cache_control, body.to_vec()))
    }

    #[tokio::test]
    async fn png_without_a_stored_png_serves_large() {
        let (state, dir) = setup(None).await;
        let (content_type, cache_control, body) = request(&state, "png").await.expect("fallback");
        assert_eq!(content_type, "image/webp");
        assert_eq!(body, b"LARGE-WEBP");
        assert_eq!(
            cache_control, PNG_FALLBACK_CACHE_CONTROL,
            "a substitute is never pinned immutable to the png URL"
        );
        // A direct hit keeps the long immutable header.
        let (_, direct, _) = request(&state, "large").await.expect("large");
        assert_eq!(direct, IMAGE_CACHE_CONTROL);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn png_refused_upstream_serves_large_without_reprobing() {
        let (state, dir) = setup(Some(PNG)).await;
        // The provider refused the PNG (as a definitive 4xx would record it). Repeated views
        // are answered from the negative cache — no upstream probe — then from large.
        state.images.seed_unavailable("mtg", "png", "ext-png", PNG);
        for _ in 0..2 {
            let (content_type, cache_control, body) = request(&state, "png")
                .await
                .expect("fallback, with no upstream request");
            assert_eq!(content_type, "image/webp");
            assert_eq!(cache_control, PNG_FALLBACK_CACHE_CONTROL);
            assert_eq!(body, b"LARGE-WEBP");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn an_unseeded_png_does_reach_upstream() {
        // Negative control for the test above: without the negative-cache entry the PNG is
        // probed, the offline client fails it as a transient error, and there's no fallback.
        let (state, dir) = setup(Some(PNG)).await;
        assert_eq!(
            request(&state, "png").await.err(),
            Some(StatusCode::BAD_GATEWAY)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_fallback_lifetime_matches_the_negative_cache_window() {
        assert_eq!(
            PNG_FALLBACK_CACHE_CONTROL,
            format!(
                "public, max-age={}",
                crate::catalog::images::NEGATIVE_TTL.as_secs()
            )
        );
    }

    #[tokio::test]
    async fn other_sizes_never_fall_back() {
        let (state, dir) = setup(None).await;
        assert_eq!(
            request(&state, "small").await.err(),
            Some(StatusCode::NOT_FOUND),
            "no small image stored → 404, not some other rendition"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
