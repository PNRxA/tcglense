//! The catalog artist & art-tag statistics: `GET /api/games/{game}/stats/artists` is a public,
//! shared-cacheable catalog read — the same for every visitor — folded once per catalog epoch.
//!
//! Drives the real router: over the seeded dummy catalog for the wire shape (co-credits split,
//! art tags loaded, signature tags present), and over hand-built fixtures for exact values, the
//! foil-★ fold, the tags-absent shape and the epoch-keyed memo.

use chrono::Utc;
use sea_orm::sea_query::Expr;
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, EntityTrait, IntoActiveModel, NotSet,
    QueryFilter,
};

use super::harness::*;
use crate::catalog::ingest_state::{self, StateFields};
use crate::entities::{art_tag, card, card_art_tag};

/// Insert a printing (internal id `id`, card id `ext-{id}`).
async fn printing(
    app: &TestApp,
    id: i32,
    name: &str,
    artist: Option<&str>,
    art: Option<&str>,
    released: Option<&str>,
    folded_onto: Option<i32>,
) {
    let model = card::Model {
        name: name.to_string(),
        artist: artist.map(str::to_string),
        illustration_id: art.map(str::to_string),
        released_at: released.map(str::to_string),
        folded_onto_id: folded_onto,
        ..crate::test_support::card_model(id)
    };
    card::Entity::insert(model.into_active_model())
        .exec(&app.state.db)
        .await
        .expect("insert printing");
}

/// Insert a dated, illustrated printing with its credit and recorded artist ids
/// (`cards.artist_ids`, comma-joined; `None` = not recorded).
async fn credited(app: &TestApp, id: i32, artist: &str, artist_ids: Option<&str>) {
    let model = card::Model {
        name: format!("Card {id}"),
        artist: Some(artist.to_string()),
        artist_ids: artist_ids.map(str::to_string),
        illustration_id: Some(format!("art-{id}")),
        released_at: Some("2001-01-01".to_string()),
        ..crate::test_support::card_model(id)
    };
    card::Entity::insert(model.into_active_model())
        .exec(&app.state.db)
        .await
        .expect("insert credited printing");
}

async fn tag(app: &TestApp, slug: &str, arts: &[&str]) {
    art_tag::ActiveModel {
        id: NotSet,
        game: Set("mtg".into()),
        scryfall_id: Set(format!("tag-{slug}")),
        slug: Set(slug.into()),
        label: Set(slug.to_uppercase()),
        description: Set(None),
        taggings_count: Set(arts.len() as i32),
        created_at: Set(Utc::now()),
    }
    .insert(&app.state.db)
    .await
    .expect("insert art tag");
    for art in arts {
        card_art_tag::ActiveModel {
            id: NotSet,
            game: Set("mtg".into()),
            tag_slug: Set(slug.into()),
            illustration_id: Set((*art).into()),
        }
        .insert(&app.state.db)
        .await
        .expect("insert art tag mapping");
    }
}

/// Record a finished art-tag ingest — what moves the catalog epoch after a tag refresh.
async fn finish_tag_ingest(app: &TestApp, version: &str) {
    let now = Utc::now();
    ingest_state::put(
        &app.state.db,
        StateFields {
            game: "mtg",
            dataset: crate::scryfall::DATASET_ART_TAGS,
            status: "complete",
            source_updated_at: Some(version),
            detail: "test",
            sets_imported: 0,
            cards_imported: 0,
            started_at: now,
            finished_at: Some(now),
        },
    )
    .await
    .expect("record tag ingest");
}

fn row<'b>(body: &'b Value, name: &str) -> &'b Value {
    body["artists"]["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == name)
        .unwrap_or_else(|| panic!("no row for {name}: {body}"))
}

#[tokio::test]
async fn artist_stats_are_public_shared_cacheable_and_well_formed_over_the_seed() {
    let app = test_app_with_catalog().await;

    let (status, headers, body) = send(&app, get("/api/games/mtg/stats/artists")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        cache_control(&headers),
        Some(crate::handlers::cache::PUBLIC_CATALOG_CACHE),
        "the same for every visitor, so browser + CDN cacheable"
    );
    assert!(headers.contains_key("etag"));
    assert_eq!(body["sort"], "printings");

    let artists = &body["artists"];
    let rows = artists["rows"].as_array().unwrap();
    // The seed's three base-set artists and its 21 guests (`scryfall::dummy::GUEST_ARTISTS`):
    // the co-credits are split — their names are rows, the joined credits aren't — save the
    // one guest whose single id makes `"Dummy Rook & Wren"` one artist.
    assert_eq!(artists["total_artists"], 24, "{artists}");
    assert_eq!(rows.len(), 24);
    let ampersands: Vec<&str> = rows
        .iter()
        .map(|r| r["name"].as_str().unwrap())
        .filter(|name| name.contains('&'))
        .collect();
    assert_eq!(ampersands, ["Dummy Rook & Wren"]);
    assert!(artists["multi_artist_printings"].as_u64().unwrap() > 0);
    let summed: u64 = rows.iter().map(|r| r["printings"].as_u64().unwrap()).sum();
    assert_eq!(
        summed,
        artists["credited_printings"].as_u64().unwrap()
            + artists["multi_artist_printings"].as_u64().unwrap(),
        "each co-artist is credited with the whole printing"
    );
    let printings: Vec<u64> = rows
        .iter()
        .map(|r| r["printings"].as_u64().unwrap())
        .collect();
    assert!(printings.windows(2).all(|w| w[0] >= w[1]), "{printings:?}");
    for row in rows {
        assert!(row["illustrations"].as_u64().unwrap() <= row["printings"].as_u64().unwrap());
        assert!(row["first_year"].as_i64().unwrap() <= row["last_year"].as_i64().unwrap());
        assert!(row["top_artwork"]["card_id"].is_string(), "{row}");
        assert!(row["tagged_artworks"].as_u64().is_some(), "{row}");
    }
    // The reprinted relic's one painting is Corvid's most-printed artwork.
    let corvid = row(&body, "Dummy Corvid");
    assert_eq!(corvid["top_artwork"]["name"], "Dummy Reprinted Relic");
    assert_eq!(corvid["top_artwork"]["printings"], 2);
    // Ashgrove paints woodlands: a signature tag clearing every floor.
    let ashgrove = row(&body, "Dummy Ashgrove");
    let signature = ashgrove["signature_tags"]
        .as_array()
        .expect("signature tags");
    assert!(
        signature.iter().any(|t| t["slug"] == "woodland"),
        "{signature:?}"
    );
    for tag in signature {
        assert!(tag["lift"].as_f64().unwrap() >= body["signature_min_lift"].as_f64().unwrap());
        assert!(
            tag["artworks"].as_u64().unwrap() >= body["signature_min_support"].as_u64().unwrap()
        );
    }

    let art_tags = &body["art_tags"];
    assert!(
        art_tags["tagged_artworks"].as_u64().unwrap() > 0,
        "{art_tags}"
    );
    let common: Vec<&str> = art_tags["common"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["slug"].as_str().unwrap())
        .collect();
    let broad: Vec<&str> = art_tags["broad"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["slug"].as_str().unwrap())
        .collect();
    // Expanded ancestors are set aside as broad; their children are the subjects.
    assert!(
        common.contains(&"woodland") && common.contains(&"relic"),
        "{common:?}"
    );
    assert!(
        broad.contains(&"landscape") && broad.contains(&"animal"),
        "{broad:?}"
    );
    assert!(!common.contains(&"landscape"));

    // The other ordering is the same computation, another pick.
    let (status, _, by_art) =
        send(&app, get("/api/games/mtg/stats/artists?sort=illustrations")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(by_art["sort"], "illustrations");
    assert_eq!(by_art["art_tags"], body["art_tags"]);
    let illustrations: Vec<u64> = by_art["artists"]["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["illustrations"].as_u64().unwrap())
        .collect();
    assert!(illustrations.windows(2).all(|w| w[0] >= w[1]));
}

/// The seeded leaderboard runs past the SPA's first page (`LEADERBOARD_PREVIEW`, 20 rows in
/// `web/src/composables/useArtistStats.ts`), so its "Show more" is real offline — and the rows
/// past it are the seed's one-printing guests, in name order after the counts.
#[tokio::test]
async fn the_seeded_leaderboard_runs_past_the_first_page() {
    const SPA_FIRST_PAGE: usize = 20;
    let app = test_app_with_catalog().await;
    let (status, _, body) = send(&app, get("/api/games/mtg/stats/artists")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let names: Vec<&str> = body["artists"]["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap())
        .collect();
    assert!(names.len() > SPA_FIRST_PAGE, "{names:?}");
    assert_eq!(
        &names[SPA_FIRST_PAGE..],
        ["Dummy Marlow", "Dummy Nettle", "Dummy Oriel", "Dummy Pike"]
    );
    // The guests the other stats work leans on: a name inside another, on different cards; a
    // co-credit whose artists also paint solo; a one-id `&` name, kept whole.
    for (name, printings) in [
        ("Dummy Lee", 1),
        ("Dummy Leeward", 2),
        ("Dummy Moss", 2),
        ("Dummy Fenwick", 2),
        ("Dummy Rook & Wren", 2),
    ] {
        assert_eq!(row(&body, name)["printings"], printings, "{name}");
        assert_eq!(row(&body, name)["illustrations"], printings, "{name}");
    }
}

/// A double-sided printing whose faces have different painters, stored as `map_card` stores
/// one (the faces' joined credit, two ids, the front face's artwork): the front painting is
/// the front artist's alone, the back artist keeps the printing — read through the real load.
#[tokio::test]
async fn a_double_sided_printings_artwork_is_the_front_artists() {
    let app = test_app().await;
    for (id, layout) in [(1, "transform"), (2, "split")] {
        let model = card::Model {
            name: format!("Card {id}"),
            layout: Some(layout.to_string()),
            artist: Some(format!("Front {id} & Back {id}")),
            artist_ids: Some(format!("front-{id},back-{id}")),
            illustration_id: Some(format!("art-{id}")),
            released_at: Some("2016-04-08".to_string()),
            ..crate::test_support::card_model(id)
        };
        card::Entity::insert(model.into_active_model())
            .exec(&app.state.db)
            .await
            .expect("insert printing");
    }

    let (status, _, body) = send(&app, get("/api/games/mtg/stats/artists")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["artists"]["multi_artist_printings"], 2);
    assert_eq!(body["artists"]["illustrations"], 2);
    let front = row(&body, "Front 1");
    assert_eq!(
        (&front["printings"], &front["illustrations"]),
        (&1.into(), &1.into())
    );
    assert_eq!(front["top_artwork"]["illustration_id"], "art-1");
    let back = row(&body, "Back 1");
    assert_eq!(back["printings"], 1, "the back face is on the printing");
    assert_eq!(
        back["illustrations"], 0,
        "but the stored artwork is the front's"
    );
    assert!(back["top_artwork"].is_null(), "{back}");
    assert_eq!(back["first_year"], 2016);
    // A split card's one artwork is both halves' painters'.
    assert_eq!(row(&body, "Back 2")["illustrations"], 1);
    assert_eq!(
        row(&body, "Back 2")["top_artwork"]["illustration_id"],
        "art-2"
    );
}

#[tokio::test]
async fn unknown_games_and_sorts_are_refused() {
    let app = test_app().await;
    let (status, headers, _) = send(&app, get("/api/games/nope/stats/artists")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_ne!(
        cache_control(&headers),
        Some(crate::handlers::cache::PUBLIC_CATALOG_CACHE),
        "an error is never shared-cached"
    );
    for bad in ["name", "PRINTINGS", "illustrations,printings"] {
        let (status, _, body) = send(
            &app,
            get(&format!("/api/games/mtg/stats/artists?sort={bad}")),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}: {body}");
    }
}

/// Exact values over hand-built printings: the ★ fold, the co-credit split, the artwork count,
/// the years, the most-printed artwork, and the tags-absent shape — then a tag refresh (which
/// moves the epoch) brings the tag fields in.
#[tokio::test]
async fn artists_are_counted_off_the_listed_printings_and_tags_absent_is_null() {
    let app = test_app().await;
    printing(
        &app,
        1,
        "Bolt",
        Some("Ann"),
        Some("bolt"),
        Some("1994-08-01"),
        None,
    )
    .await;
    printing(
        &app,
        2,
        "Bolt",
        Some("Ann"),
        Some("bolt"),
        Some("2010-07-01"),
        None,
    )
    .await;
    printing(
        &app,
        3,
        "Giant",
        Some("Ann & Bo"),
        Some("giant"),
        Some("2005-01-01"),
        None,
    )
    .await;
    // A foil-★ variant folded onto #1: part of its base, never a printing of its own.
    printing(
        &app,
        4,
        "Bolt",
        Some("Ann"),
        Some("bolt"),
        Some("2020-01-01"),
        Some(1),
    )
    .await;
    printing(&app, 5, "Bear", Some("Bo"), None, None, None).await;
    printing(
        &app,
        6,
        "Mystery",
        None,
        Some("myst"),
        Some("2001-01-01"),
        None,
    )
    .await;

    let (status, _, body) = send(&app, get("/api/games/mtg/stats/artists")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let artists = &body["artists"];
    assert_eq!(artists["total_artists"], 2);
    assert_eq!(artists["printings"], 5);
    assert_eq!(artists["credited_printings"], 4);
    assert_eq!(artists["multi_artist_printings"], 1);
    assert_eq!(artists["illustrations"], 3);
    assert_eq!(artists["limit"], 100);

    let ann = row(&body, "Ann");
    assert_eq!(ann["printings"], 3, "the folded ★ is not counted");
    assert_eq!(
        ann["illustrations"], 2,
        "a reprint of the same painting is one artwork"
    );
    assert_eq!(ann["first_year"], 1994);
    assert_eq!(
        ann["last_year"], 2010,
        "the folded ★'s date is not hers either"
    );
    assert_eq!(ann["top_artwork"]["illustration_id"], "bolt");
    assert_eq!(ann["top_artwork"]["printings"], 2);
    assert_eq!(
        ann["top_artwork"]["card_id"], "ext-1",
        "shown through its earliest printing"
    );
    let bo = row(&body, "Bo");
    assert_eq!(bo["printings"], 2);
    assert_eq!(bo["illustrations"], 1);
    assert_eq!(
        (bo["first_year"].as_i64(), bo["last_year"].as_i64()),
        (Some(2005), Some(2005))
    );

    // Tags absent: `null`, never zeros or `[]`.
    assert!(body.as_object().unwrap().contains_key("art_tags"));
    assert!(body["art_tags"].is_null(), "{body}");
    assert!(ann["tagged_artworks"].is_null() && ann["signature_tags"].is_null());

    // Tags arrive without the epoch moving: the memo still answers (once per epoch).
    tag(&app, "lightning", &["bolt"]).await;
    tag(&app, "creature", &["giant", "myst"]).await;
    tag(&app, "giant", &["giant"]).await;
    let (_, _, same) = send(&app, get("/api/games/mtg/stats/artists")).await;
    assert!(same["art_tags"].is_null(), "memoised for the epoch");

    // A finished tag ingest moves the epoch: recomputed, with the tag fields in.
    finish_tag_ingest(&app, "v1").await;
    let (_, _, body) = send(&app, get("/api/games/mtg/stats/artists")).await;
    let art_tags = &body["art_tags"];
    assert_eq!(art_tags["artworks"], 3);
    assert_eq!(art_tags["tagged_artworks"], 3);
    assert_eq!(art_tags["tags"], 3);
    let slugs = |list: &Value| -> Vec<String> {
        list.as_array()
            .unwrap()
            .iter()
            .map(|t| t["slug"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(slugs(&art_tags["broad"]), ["creature"], "giant nests in it");
    assert_eq!(art_tags["broad"][0]["nested"], 1);
    assert_eq!(slugs(&art_tags["common"]), ["giant", "lightning"]);
    let ann = row(&body, "Ann");
    assert_eq!(ann["tagged_artworks"], 2);
    assert!(
        ann["signature_tags"].is_null(),
        "two tagged artworks is under the floor"
    );
}

/// The leaderboard's artist link is the card search's `a:` filter on the split name: it finds
/// the artist's solo and co-credited printings, a name with spaces, quotes and an ampersand
/// in its co-credit included.
#[tokio::test]
async fn an_artist_name_searches_to_their_printings() {
    let app = test_app().await;
    printing(
        &app,
        1,
        "Solo",
        Some("Jo O'Neil"),
        Some("a"),
        Some("2001-01-01"),
        None,
    )
    .await;
    printing(
        &app,
        2,
        "Duo",
        Some("Jo O'Neil & Kev"),
        Some("b"),
        Some("2002-01-01"),
        None,
    )
    .await;
    printing(
        &app,
        3,
        "Other",
        Some("Kev"),
        Some("c"),
        Some("2003-01-01"),
        None,
    )
    .await;

    let (_, _, stats) = send(&app, get("/api/games/mtg/stats/artists")).await;
    assert_eq!(row(&stats, "Jo O'Neil")["printings"], 2);

    // What the SPA writes for that row: `a:"Jo O'Neil"` (URL-encoded).
    let (status, _, body) = send(
        &app,
        get("/api/games/mtg/cards?q=a%3A%22Jo%20O%27Neil%22&sort=name"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let mut names: Vec<&str> = body["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["Duo", "Solo"]);
}

/// A credit holding ` & ` is one artist when the printing records exactly one artist id; two
/// ids, or none recorded, split it.
#[tokio::test]
async fn a_one_id_ampersand_credit_is_one_artist() {
    let app = test_app().await;
    credited(&app, 1, "Greg & Tim Hildebrandt", Some("hildebrandts")).await;
    credited(&app, 2, "Ann & Bo", Some("ann,bo")).await;
    credited(&app, 3, "Cy & Di", None).await;
    credited(&app, 4, "Ed & Flo", Some("")).await;

    let (status, _, body) = send(&app, get("/api/games/mtg/stats/artists")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let artists = &body["artists"];
    assert_eq!(artists["credited_printings"], 4);
    assert_eq!(
        artists["multi_artist_printings"], 3,
        "the one-id credit is not a co-credit"
    );
    let mut names: Vec<&str> = artists["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "Ann",
            "Bo",
            "Cy",
            "Di",
            "Ed",
            "Flo",
            "Greg & Tim Hildebrandt"
        ]
    );
    assert_eq!(row(&body, "Greg & Tim Hildebrandt")["printings"], 1);
}

/// The foil-★ fold moves the memo's epoch on its own: the real tick records the card import
/// complete before the fold pass runs, so a memo computed in between must not outlive it.
#[tokio::test]
async fn a_fold_change_moves_the_epoch_without_an_ingest_row() {
    let app = test_app().await;
    printing(
        &app,
        1,
        "Bolt",
        Some("Ann"),
        Some("bolt"),
        Some("2001-01-01"),
        None,
    )
    .await;
    printing(
        &app,
        2,
        "Bolt",
        Some("Ann"),
        Some("bolt"),
        Some("2020-01-01"),
        None,
    )
    .await;

    let (_, _, before) = send(&app, get("/api/games/mtg/stats/artists")).await;
    assert_eq!(before["artists"]["printings"], 2, "{before}");
    assert_eq!(row(&before, "Ann")["last_year"], 2020);

    // The fold pass folds #2 (a ★) onto #1 — no ingest row moves.
    card::Entity::update_many()
        .col_expr(card::Column::FoldedOntoId, Expr::value(1))
        .filter(card::Column::Id.eq(2))
        .exec(&app.state.db)
        .await
        .expect("fold the star");

    let (_, _, after) = send(&app, get("/api/games/mtg/stats/artists")).await;
    assert_eq!(after["artists"]["printings"], 1, "{after}");
    let ann = row(&after, "Ann");
    assert_eq!(ann["printings"], 1);
    assert_eq!(ann["last_year"], 2001, "the folded ★ is no longer counted");
    assert_eq!(ann["top_artwork"]["printings"], 1);
}

/// The card-search names (`Card N`) that `q` lists, sorted.
async fn listed(app: &TestApp, q: &str) -> Vec<String> {
    let encoded: String = q
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect();
    let uri = format!("/api/games/mtg/cards?q={encoded}&sort=name&page_size=100");
    let (status, _, body) = send(app, get(&uri)).await;
    assert_eq!(status, StatusCode::OK, "{q}: {body}");
    let mut names: Vec<String> = body["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap().to_string())
        .collect();
    names.sort_unstable();
    names
}

/// The artist link is the card search's exact-artist leaf, `a="<name>"` (one whole credited
/// artist — `scryfall::search::compile::artist`): every leaderboard row's link lists exactly
/// the printings the row counts — a name inside another credit (`Kev` in `Kev Walker`, `Ann
/// Lee` in `Joann Lee`) no longer pulls that credit in, and a co-credit (` & `, ` // `) is found
/// by each of its artists. The `a:` substring leaf is unchanged beside it. The one gap (a half
/// of a one-id ` & ` duo) is pinned in `scryfall::search::artist_exact_tests`.
#[tokio::test]
async fn the_artist_link_lists_exactly_the_rows_printings() {
    let app = test_app().await;
    credited(&app, 1, "Kev", None).await;
    credited(&app, 2, "Kev Walker", None).await;
    credited(&app, 3, "Kev & Ann Lee", Some("id-kev,id-ann")).await;
    credited(&app, 4, "Joann Lee", None).await;
    credited(&app, 5, "Ann Lee // Kev Walker", Some("id-ann,id-kw")).await;
    credited(&app, 6, "Greg & Tim Hildebrandt", Some("id-duo")).await;

    let (_, _, stats) = send(&app, get("/api/games/mtg/stats/artists")).await;
    let rows = stats["artists"]["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 5, "{stats}");
    for artist in rows {
        let name = artist["name"].as_str().unwrap();
        let link = listed(&app, &format!("a=\"{name}\"")).await;
        assert_eq!(
            link.len() as u64,
            artist["printings"].as_u64().unwrap(),
            "{name}: {link:?}"
        );
    }
    assert_eq!(listed(&app, "a=\"Kev\"").await, ["Card 1", "Card 3"]);
    assert_eq!(listed(&app, "a=\"Ann Lee\"").await, ["Card 3", "Card 5"]);
    assert_eq!(
        listed(&app, "a=\"Greg & Tim Hildebrandt\"").await,
        ["Card 6"]
    );
    // `a:` is still the substring search.
    assert_eq!(
        listed(&app, "a:Kev").await,
        ["Card 1", "Card 2", "Card 3", "Card 5"]
    );
}
