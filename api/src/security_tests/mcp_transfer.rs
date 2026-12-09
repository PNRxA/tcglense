//! The MCP server's import / export tools — `import_collection`, `get_import_job`,
//! `export_holdings`, `import_deck`, `export_deck` — driven through the real router over the
//! seeded dummy catalog: each against its REST twin (the tools call the REST handlers' own
//! bodies, so the same paste gives the same summary and an export page is the REST file's
//! lines), the reconcile modes and the replace wipe guard, Moxfield's disabled link import,
//! paging with exact totals, owner scoping (a foreign deck or job is the one not-found),
//! read-only credentials, the deck importer's row cap, and the per-user rate classes the
//! tools charge themselves (`Import` for both imports, `Analytics` for `export_holdings`),
//! shared with the REST routes.

use sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter};

use super::harness::*;
use super::mcp::{
    BLUE_DRAKE, WHITE_SENTINEL, call, mcp_app, structured, tool_error, user_with_key,
};
use super::mcp_decks::{deck_user, new_deck};
use crate::collection_import::jobs::JobStatus;
use crate::collection_import::{ImportSummary, ReconcileMode};
use crate::entities::prelude::{CollectionItem, Deck, User};
use crate::entities::user;

/// A pasted card list over the dummy catalog: a foil Sentinel (`dmb` 1), three Drakes
/// (`dmb` 2) and a line the catalog does not hold.
const LIST: &str = "# binder\n2 Card One (dmb) 1 *F*\n3x Card Two (DMB) 2\n1 Ghost (zzz) 999\n";

/// One card's collection counts through `get_holdings`: `(regular, foil)`.
async fn owned(app: &TestApp, key: &str, card: &str) -> (i64, i64) {
    let held = structured(&call(app, key, "get_holdings", json!({ "card_ids": [card] })).await);
    let counts = &held["holdings"][0]["collection"];
    (
        counts["quantity"].as_i64().expect("quantity"),
        counts["foil_quantity"].as_i64().expect("foil_quantity"),
    )
}

/// How many holdings rows the collection has, across every user.
async fn collection_rows(app: &TestApp) -> u64 {
    CollectionItem::find().count(&app.state.db).await.unwrap()
}

/// A REST paste import: `(status, body)`.
async fn rest_paste(app: &TestApp, session: &str, mode: &str, text: &str) -> (StatusCode, Value) {
    let request = Request::builder()
        .method("POST")
        .uri(format!("/api/collection/mtg/import/text?mode={mode}"))
        .header(AUTHORIZATION, format!("Bearer {session}"))
        .header(CONTENT_TYPE, "text/plain")
        .body(Body::from(text.to_string()))
        .unwrap();
    let (status, _, body) = send(app, request).await;
    (status, body)
}

/// The REST summary in the tool's names.
fn as_tool_result(rest: &Value) -> Value {
    json!({
        "mode": rest["mode"],
        "read_as": rest["provider"],
        "total_rows": rest["total_rows"],
        "distinct_cards": rest["distinct_cards"],
        "matched_cards": rest["matched_cards"],
        "unmatched_cards": rest["unmatched_cards"],
        "unmatched_sample": rest["unmatched_sample"],
        "unmatched_sample_truncated": false,
        "regular_copies": rest["regular_copies"],
        "foil_copies": rest["foil_copies"],
        "removed_cards": rest["removed_cards"],
    })
}

/// A REST download's body: `(status, text)`.
async fn rest_file(app: &TestApp, session: &str, uri: &str) -> String {
    let (status, _, body) = send_text(app, get_with_bearer(uri, session)).await;
    assert_eq!(status, StatusCode::OK, "{uri}: {body}");
    body
}

async fn user_id(app: &TestApp, email: &str) -> i32 {
    User::find()
        .filter(user::Column::Email.eq(email))
        .one(&app.state.db)
        .await
        .unwrap()
        .expect("registered")
        .id
}

#[tokio::test]
async fn a_pasted_list_imports_now_as_the_rest_paste_does_and_every_mode_applies() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-import@example.com").await;

    let first =
        structured(&call(&app, &key, "import_collection", json!({ "content": LIST })).await);
    assert_eq!(first["source"], "content");
    assert_eq!(first["status"], "complete");
    // Merge is the default.
    assert_eq!(first["mode"], "merge");
    assert!(first.get("job_id").is_none(), "{first:?}");
    let result = &first["result"];
    assert_eq!(result["matched_cards"], 2);
    assert_eq!(result["unmatched_cards"], 1);
    assert_eq!(result["unmatched_sample"].as_array().map(Vec::len), Some(1));
    assert_eq!(result["foil_copies"], 2);
    assert_eq!(result["regular_copies"], 3);
    assert_eq!(owned(&app, &key, WHITE_SENTINEL).await, (0, 2));
    assert_eq!(owned(&app, &key, BLUE_DRAKE).await, (3, 0));

    // The REST paste, for a second user: the same summary.
    let (other_session, _) = deck_user(&app, "mcp-import-rest@example.com").await;
    let (status, rest) = rest_paste(&app, &other_session, "merge", LIST).await;
    assert_eq!(status, StatusCode::OK, "{rest:?}");
    assert_eq!(as_tool_result(&rest), *result);

    // Merge is additive: a second paste doubles the counts.
    structured(
        &call(
            &app,
            &key,
            "import_collection",
            json!({ "content": LIST, "mode": "merge" }),
        )
        .await,
    );
    assert_eq!(owned(&app, &key, WHITE_SENTINEL).await, (0, 4));
    assert_eq!(owned(&app, &key, BLUE_DRAKE).await, (6, 0));

    // Overwrite sets the imported card and leaves the rest.
    let overwrite = structured(
        &call(
            &app,
            &key,
            "import_collection",
            json!({ "content": "5 Card Two (dmb) 2\n", "mode": "overwrite" }),
        )
        .await,
    );
    assert_eq!(overwrite["mode"], "overwrite");
    assert_eq!(overwrite["result"]["removed_cards"], 0);
    assert_eq!(owned(&app, &key, BLUE_DRAKE).await, (5, 0));
    assert_eq!(owned(&app, &key, WHITE_SENTINEL).await, (0, 4));

    // Replace: the collection becomes exactly the import.
    let replace = structured(
        &call(
            &app,
            &key,
            "import_collection",
            json!({ "content": "1 Card Two (dmb) 2\n", "mode": "replace" }),
        )
        .await,
    );
    assert_eq!(replace["result"]["removed_cards"], 1);
    assert_eq!(owned(&app, &key, WHITE_SENTINEL).await, (0, 0));
    assert_eq!(owned(&app, &key, BLUE_DRAKE).await, (1, 0));

    // A pasted CSV is sniffed like a list (here an Archidekt one).
    let csv = format!("Quantity,Name,Finish,Scryfall ID\n2,Whatever,Foil,{WHITE_SENTINEL}\n");
    let pasted_csv =
        structured(&call(&app, &key, "import_collection", json!({ "content": csv })).await);
    assert_eq!(pasted_csv["result"]["read_as"], "archidekt");
    assert_eq!(owned(&app, &key, WHITE_SENTINEL).await, (0, 2));

    // The session's own REST read agrees.
    let (status, _, list) = send(&app, get_with_bearer("/api/collection/mtg", &session)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list["total"], 2);
}

#[tokio::test]
async fn a_replace_matching_nothing_and_bad_arguments_write_nothing() {
    let app = mcp_app().await;
    let (_, key) = deck_user(&app, "mcp-import-bad@example.com").await;
    structured(&call(&app, &key, "import_collection", json!({ "content": LIST })).await);
    let before = collection_rows(&app).await;

    let cases = [
        // The wipe guard: a replace whose cards are all unknown is refused whole.
        (
            json!({ "content": "1 Ghost (zzz) 999\n", "mode": "replace" }),
            "your collection was left unchanged",
        ),
        (
            json!({ "content": "hello there\n" }),
            "doesn't look like a collection",
        ),
        (json!({}), "exactly one"),
        (json!({ "content": "   \n" }), "exactly one"),
        (
            json!({ "content": LIST, "url": "https://archidekt.com/collection/v2/1", "provider": "archidekt" }),
            "exactly one",
        ),
        (
            json!({ "content": LIST, "provider": "archidekt" }),
            "provider goes with url",
        ),
        (
            json!({ "url": "https://archidekt.com/collection/v2/1" }),
            "needs its provider",
        ),
        (
            json!({ "url": "u".repeat(501), "provider": "archidekt" }),
            "at most 500",
        ),
        // The REST link import's own refusals, passed through.
        (
            json!({ "url": "4xUdq-66IEKK6X53bhUS8Q", "provider": "moxfield" }),
            "Moxfield link import is temporarily unavailable",
        ),
        (
            json!({ "url": "garbage", "provider": "archidekt" }),
            "couldn't read a Archidekt collection id",
        ),
        (
            json!({ "url": "x", "provider": "manabox" }),
            "the app has no public collection API",
        ),
        (
            json!({ "url": "1", "provider": "deckbox" }),
            "unknown collection provider",
        ),
        (
            json!({ "content": LIST, "game": "pokemon" }),
            "unknown game",
        ),
    ];
    for (arguments, expected) in cases {
        let message = tool_error(&call(&app, &key, "import_collection", arguments.clone()).await);
        assert!(message.contains(expected), "{arguments}: {message}");
    }
    assert_eq!(collection_rows(&app).await, before);
    assert_eq!(owned(&app, &key, WHITE_SENTINEL).await, (0, 2));

    // An unknown mode is an argument that does not deserialise: JSON-RPC -32602.
    let (status, _, body) = send(
        &app,
        super::mcp::legacy(
            &key,
            "tools/call",
            json!({ "name": "import_collection", "arguments": { "content": LIST, "mode": "wipe" } }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["error"]["code"], -32602, "{body:?}");
    assert_eq!(collection_rows(&app).await, before);
}

#[tokio::test]
async fn an_import_job_is_read_by_its_owner_only() {
    let app = mcp_app().await;
    let (_, alice) = user_with_key(&app, "mcp-job-alice@example.com", "read").await;
    let (_, bob) = deck_user(&app, "mcp-job-bob@example.com").await;
    let alice_id = user_id(&app, "mcp-job-alice@example.com").await;
    let summary = ImportSummary {
        provider: "archidekt",
        mode: ReconcileMode::Replace,
        total_rows: 30,
        distinct_cards: 25,
        matched_cards: 3,
        unmatched_cards: 22,
        unmatched_sample: vec!["ghost".to_string(); 20],
        regular_copies: 3,
        foil_copies: 1,
        removed_cards: 4,
    };
    let done = app
        .state
        .imports
        .insert_for_test(alice_id, "mtg", JobStatus::Complete(summary));
    let failed = app.state.imports.insert_for_test(
        alice_id,
        "mtg",
        JobStatus::Failed("no public collection found for '1'".to_string()),
    );
    let queued = app
        .state
        .imports
        .insert_for_test(alice_id, "mtg", JobStatus::Queued);

    // A read tool: a read-only key polls its own jobs.
    let job = structured(&call(&app, &alice, "get_import_job", json!({ "job_id": done })).await);
    assert_eq!(job["job_id"], done);
    assert_eq!(job["status"], "complete");
    assert_eq!(job["result"]["mode"], "replace");
    assert_eq!(job["result"]["removed_cards"], 4);
    assert_eq!(job["result"]["unmatched_cards"], 22);
    assert_eq!(job["result"]["unmatched_sample_truncated"], true);
    assert!(job.get("error").is_none(), "{job:?}");
    let job = structured(&call(&app, &alice, "get_import_job", json!({ "job_id": failed })).await);
    assert_eq!(job["status"], "error");
    assert_eq!(job["error"], "no public collection found for '1'");
    let job = structured(&call(&app, &alice, "get_import_job", json!({ "job_id": queued })).await);
    assert_eq!(job["status"], "queued");
    assert!(job.get("result").is_none(), "{job:?}");

    // Someone else's job, an unknown one and another game's are the same not-found.
    for (key, arguments) in [
        (&bob, json!({ "job_id": done })),
        (&alice, json!({ "job_id": 999_999 })),
    ] {
        let message = tool_error(&call(&app, key, "get_import_job", arguments).await);
        assert_eq!(message, "import job not found");
    }
    let message = tool_error(
        &call(
            &app,
            &alice,
            "get_import_job",
            json!({ "job_id": done, "game": "pokemon" }),
        )
        .await,
    );
    assert!(message.contains("unknown game"), "{message}");
}

#[tokio::test]
async fn the_holdings_export_pages_the_rest_files() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-export@example.com").await;
    structured(
        &call(
            &app,
            &key,
            "import_collection",
            json!({ "content": "2 a (dmb) 1 *F*\n1 a (dmb) 1\n3 b (dmb) 2\n4 c (dmb) 3\n" }),
        )
        .await,
    );
    structured(
        &call(
            &app,
            &key,
            "add_cards",
            json!({ "list": "wishlist", "items": [{ "card_id": BLUE_DRAKE, "quantity": 2 }] }),
        )
        .await,
    );

    // One page: exactly the REST card-list file.
    let whole = structured(&call(&app, &key, "export_holdings", json!({})).await);
    let rest = rest_file(&app, &session, "/api/collection/mtg/cards/export").await;
    assert_eq!(whole["content"], rest);
    assert_eq!(whole["list"], "collection");
    assert_eq!(whole["format"], "text");
    assert_eq!(whole["filename"], "tcglense-mtg-collection-cards.txt");
    assert_eq!(whole["rows"], 3);
    assert_eq!(whole["total_rows"], 3);
    assert_eq!(whole["truncated"], false);
    assert!(whole["next_page"].is_null());
    assert_eq!(rest.lines().count(), 4, "{rest}");

    // Pages of two: the same lines, split, with the exact total and the next page.
    let first = structured(&call(&app, &key, "export_holdings", json!({ "limit": 2 })).await);
    assert_eq!(first["rows"], 2);
    assert_eq!(first["total_rows"], 3);
    assert_eq!(first["truncated"], true);
    assert_eq!(first["next_page"], 2);
    assert_eq!(
        first["filename"],
        "tcglense-mtg-collection-cards-part-1.txt"
    );
    let second = structured(
        &call(
            &app,
            &key,
            "export_holdings",
            json!({ "limit": 2, "page": 2 }),
        )
        .await,
    );
    assert_eq!(second["rows"], 1);
    assert_eq!(second["truncated"], false);
    assert_eq!(
        format!(
            "{}{}",
            first["content"].as_str().unwrap(),
            second["content"].as_str().unwrap()
        ),
        rest
    );
    let past = structured(
        &call(
            &app,
            &key,
            "export_holdings",
            json!({ "limit": 2, "page": 9 }),
        )
        .await,
    );
    assert_eq!(past["rows"], 0);
    assert_eq!(past["content"], "");
    assert_eq!(past["total_rows"], 3);

    // The filters are the listing's.
    let filtered = structured(
        &call(
            &app,
            &key,
            "export_holdings",
            json!({ "filter": "drake", "format": "names" }),
        )
        .await,
    );
    let rest = rest_file(
        &app,
        &session,
        "/api/collection/mtg/cards/export?q=drake&format=names",
    )
    .await;
    assert_eq!(filtered["content"], rest);
    assert_eq!(filtered["total_rows"], 1);

    // The CSVs: every page carries the header, and the data lines are the REST file's.
    for shape in ["archidekt", "moxfield"] {
        let rest = rest_file(
            &app,
            &session,
            &format!("/api/collection/mtg/export?format={shape}"),
        )
        .await;
        let whole =
            structured(&call(&app, &key, "export_holdings", json!({ "format": shape })).await);
        assert_eq!(whole["content"], rest, "{shape}");
        assert_eq!(
            whole["filename"],
            format!("tcglense-mtg-collection-{shape}.csv")
        );
        let mut lines = Vec::new();
        for page in 1..=2 {
            let part = structured(
                &call(
                    &app,
                    &key,
                    "export_holdings",
                    json!({ "format": shape, "limit": 2, "page": page }),
                )
                .await,
            );
            assert_eq!(part["total_rows"], 3);
            let content = part["content"].as_str().unwrap().to_string();
            let mut part_lines = content.split_inclusive("\r\n");
            assert_eq!(
                part_lines.next(),
                rest.split_inclusive("\r\n").next(),
                "{shape} header"
            );
            lines.extend(part_lines.map(str::to_string));
        }
        let rest_lines: Vec<String> = rest
            .split_inclusive("\r\n")
            .skip(1)
            .map(str::to_string)
            .collect();
        assert_eq!(lines, rest_lines, "{shape}");
    }

    // The wish list: its own REST file; it has no CSV.
    let wanted =
        structured(&call(&app, &key, "export_holdings", json!({ "list": "wishlist" })).await);
    assert_eq!(
        wanted["content"],
        rest_file(&app, &session, "/api/wishlist/mtg/cards/export").await
    );
    assert_eq!(wanted["filename"], "tcglense-mtg-wishlist-cards.txt");
    assert_eq!(wanted["total_rows"], 1);

    for (arguments, expected) in [
        (
            json!({ "list": "wishlist", "format": "archidekt" }),
            "collection only",
        ),
        (
            json!({ "format": "moxfield", "filter": "drake" }),
            "filter and set go with",
        ),
        (
            json!({ "format": "archidekt", "set": "dmb" }),
            "filter and set go with",
        ),
        (json!({ "limit": 0 }), "limit must be between 1 and 500"),
        (json!({ "limit": 501 }), "limit must be between 1 and 500"),
        (json!({ "page": 0 }), "page must be between 1 and 10000"),
        (json!({ "filter": "x".repeat(1001) }), "at most 1000"),
        (json!({ "set": "x".repeat(21) }), "at most 20"),
        (json!({ "filter": "(((" }), ""),
        (json!({ "game": "pokemon" }), "unknown game"),
    ] {
        let message = tool_error(&call(&app, &key, "export_holdings", arguments.clone()).await);
        assert!(message.contains(expected), "{arguments}: {message}");
    }
}

#[tokio::test]
async fn an_orphaned_holding_is_neither_written_nor_counted_in_any_format() {
    use crate::entities::collection_item;
    use sea_orm::{ActiveModelTrait, Set};

    let app = mcp_app().await;
    let email = "mcp-export-orphan@example.com";
    let (session, key) = deck_user(&app, email).await;
    structured(
        &call(
            &app,
            &key,
            "import_collection",
            json!({ "content": "2 a (dmb) 1 *F*\n3 b (dmb) 2\n" }),
        )
        .await,
    );
    // A holding whose card row is gone (a catalog re-import — `collection_items` has no FK
    // on `card_id`), inserted behind the handlers. It is the most recent change, so it
    // would lead the `text` listing's first page.
    let now = chrono::Utc::now() + chrono::Duration::seconds(60);
    collection_item::ActiveModel {
        user_id: Set(user_id(&app, email).await),
        game: Set("mtg".into()),
        card_id: Set(999_999),
        quantity: Set(4),
        foil_quantity: Set(1),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&app.state.db)
    .await
    .expect("insert orphan holding");

    // Every format counts written rows only: the two held printings.
    let rest = rest_file(&app, &session, "/api/collection/mtg/cards/export").await;
    let text = structured(&call(&app, &key, "export_holdings", json!({})).await);
    assert_eq!(
        text["content"], rest,
        "the streamed file skips the orphan too"
    );
    for format in ["text", "archidekt", "moxfield"] {
        let whole =
            structured(&call(&app, &key, "export_holdings", json!({ "format": format })).await);
        assert_eq!(whole["total_rows"], 2, "{format}");
        assert_eq!(whole["rows"], 2, "{format}");
    }

    // A one-row page is a written line, never an empty page standing for the orphan.
    let first = structured(&call(&app, &key, "export_holdings", json!({ "limit": 1 })).await);
    assert_eq!(first["rows"], 1);
    assert_eq!(first["total_rows"], 2);
    assert!(
        !first["content"].as_str().unwrap().is_empty(),
        "{}",
        first["content"]
    );
    let second = structured(
        &call(
            &app,
            &key,
            "export_holdings",
            json!({ "limit": 1, "page": 2 }),
        )
        .await,
    );
    assert_eq!(second["truncated"], false);
    assert_eq!(
        format!(
            "{}{}",
            first["content"].as_str().unwrap(),
            second["content"].as_str().unwrap()
        ),
        rest
    );
}

#[tokio::test]
async fn a_deck_imports_as_the_rest_route_does_and_exports_as_its_file() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-deck-import@example.com").await;
    let list =
        "Commander\n1 Card One (dmb) 1\n\nMainboard\n2 Card Two (dmb) 2 *F*\n1 Ghost (zzz) 999\n";

    let imported = structured(
        &call(
            &app,
            &key,
            "import_deck",
            json!({ "provider": "moxfield", "content": list, "format": "text", "name": "From a list" }),
        )
        .await,
    );
    let deck_id = imported["deck"]["deck_id"].as_i64().expect("deck_id");
    assert_eq!(imported["deck"]["name"], "From a list");
    assert_eq!(imported["deck"]["card_count"], 3);
    assert_eq!(imported["provider"], "moxfield");
    assert_eq!(imported["total_rows"], 3);
    assert_eq!(imported["matched_cards"], 2);
    assert_eq!(imported["unmatched_cards"], 1);
    assert_eq!(imported["unmatched_sample_truncated"], false);
    assert_eq!(
        imported["deck"]["url"],
        format!("https://sitemap.test/decks/mtg/{deck_id}")
    );

    // The REST route, for the same user: the same counts and the same deck contents.
    let (status, _, rest) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/decks/mtg/import",
            &session,
            json!({ "provider": "moxfield", "contents": list, "format": "text", "name": "From a list" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{rest:?}");
    for field in [
        "total_rows",
        "matched_cards",
        "unmatched_cards",
        "unmatched_sample",
    ] {
        assert_eq!(rest[field], imported[field], "{field}");
    }
    let rest_id = rest["deck"]["id"].as_i64().expect("id");

    // export_deck is the REST file, in every format.
    for (format, rest_format) in [
        ("text", "moxfield-text"),
        ("archidekt", "archidekt"),
        ("moxfield", "moxfield"),
    ] {
        let exported = structured(
            &call(
                &app,
                &key,
                "export_deck",
                json!({ "deck_id": deck_id, "format": format }),
            )
            .await,
        );
        let file = rest_file(
            &app,
            &session,
            &format!("/api/decks/mtg/{deck_id}/export?format={rest_format}"),
        )
        .await;
        assert_eq!(exported["content"], file, "{format}");
        assert_eq!(exported["deck_id"], deck_id);
        assert_eq!(exported["deck_name"], "From a list");
        assert_eq!(exported["total_rows"], 2);
        assert_eq!(exported["truncated"], false);
        // The two imports made the same deck.
        let twin = rest_file(
            &app,
            &session,
            &format!("/api/decks/mtg/{rest_id}/export?format={rest_format}"),
        )
        .await;
        assert_eq!(twin, file, "{format}");
    }
    let text = structured(&call(&app, &key, "export_deck", json!({ "deck_id": deck_id })).await);
    assert_eq!(text["format"], "text");
    assert_eq!(
        text["filename"],
        format!("tcglense-mtg-deck-{deck_id}-moxfield.txt")
    );

    // A page restates the section it starts in, so each page reads back on its own.
    let second = structured(
        &call(
            &app,
            &key,
            "export_deck",
            json!({ "deck_id": deck_id, "limit": 1, "page": 2 }),
        )
        .await,
    );
    assert_eq!(second["rows"], 1);
    assert_eq!(second["truncated"], false);
    let content = second["content"].as_str().unwrap();
    assert!(
        !content.starts_with(|c: char| c.is_ascii_digit()),
        "{content}"
    );
    let first = structured(
        &call(
            &app,
            &key,
            "export_deck",
            json!({ "deck_id": deck_id, "limit": 1 }),
        )
        .await,
    );
    assert_eq!(first["next_page"], 2);

    // Round trip: the export imports back into the same deck.
    let again = structured(
        &call(
            &app,
            &key,
            "import_deck",
            json!({ "provider": "moxfield", "content": text["content"], "format": "text" }),
        )
        .await,
    );
    assert_eq!(again["deck"]["name"], "Imported Moxfield deck");
    assert_eq!(again["unmatched_cards"], 0);
    let again_id = again["deck"]["deck_id"].as_i64().unwrap();
    let round = structured(&call(&app, &key, "export_deck", json!({ "deck_id": again_id })).await);
    assert_eq!(round["content"], text["content"]);
}

#[tokio::test]
async fn deck_import_refusals_create_nothing_and_a_foreign_deck_is_not_found() {
    let app = mcp_app().await;
    let (_, alice) = deck_user(&app, "mcp-deck-io-alice@example.com").await;
    let (_, bob) = deck_user(&app, "mcp-deck-io-bob@example.com").await;
    let alices = new_deck(&app, &alice, json!({ "name": "Alice's" })).await;
    let before = Deck::find().count(&app.state.db).await.unwrap();

    let too_many = "1 Card One (dmb) 1\n".repeat(2001);
    for (arguments, expected) in [
        (
            json!({ "provider": "moxfield", "content": too_many, "format": "text" }),
            "the limit is 2000",
        ),
        (
            json!({ "provider": "moxfield", "content": "1 Ghost (zzz) 999\n", "format": "text" }),
            "no deck was created",
        ),
        (
            json!({ "provider": "archidekt", "content": "1 Card One (dmb) 1\n", "format": "text" }),
            "must use its CSV export",
        ),
        (
            json!({ "provider": "moxfield", "url": "https://moxfield.com/decks/abc" }),
            "Moxfield live import is temporarily unavailable",
        ),
        (
            json!({ "provider": "archidekt", "url": "https://archidekt.com/decks/1", "name": "Mine" }),
            "name and format go with pasted content",
        ),
        (
            json!({ "provider": "moxfield", "content": "1 Card One (dmb) 1\n" }),
            "needs its format",
        ),
        (json!({ "provider": "moxfield" }), "exactly one"),
        (
            json!({ "provider": "deckbox", "content": "1 Card One (dmb) 1\n", "format": "text" }),
            "unknown deck provider",
        ),
        (
            json!({ "provider": "moxfield", "content": "1 Card One (dmb) 1\n", "format": "text", "name": "n".repeat(201) }),
            "at most 200",
        ),
    ] {
        let message = tool_error(&call(&app, &alice, "import_deck", arguments.clone()).await);
        assert!(message.contains(expected), "{arguments}: {message}");
    }
    assert_eq!(Deck::find().count(&app.state.db).await.unwrap(), before);

    // Someone else's deck and an unknown id are the one "deck not found".
    for deck_id in [alices, 999_999] {
        let message =
            tool_error(&call(&app, &bob, "export_deck", json!({ "deck_id": deck_id })).await);
        assert_eq!(message, "deck not found");
    }
    for (arguments, expected) in [
        (json!({ "deck_id": 0 }), "positive integer"),
        (
            json!({ "deck_id": alices, "limit": 501 }),
            "limit must be between",
        ),
        (
            json!({ "deck_id": alices, "page": 10_001 }),
            "page must be between",
        ),
    ] {
        let message = tool_error(&call(&app, &alice, "export_deck", arguments.clone()).await);
        assert!(message.contains(expected), "{arguments}: {message}");
    }
}

#[tokio::test]
async fn a_read_only_credential_can_export_but_never_import() {
    let app = mcp_app().await;
    let email = "mcp-transfer-ro@example.com";
    let (session, writer) = deck_user(&app, email).await;
    structured(
        &call(
            &app,
            &writer,
            "import_collection",
            json!({ "content": LIST }),
        )
        .await,
    );
    let deck_id = new_deck(&app, &writer, json!({ "name": "Kept" })).await;
    let (status, _, body) = send(
        &app,
        json_with_bearer(
            "POST",
            "/api/auth/api-keys",
            &session,
            json!({ "name": "ro", "scope": "read" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    let reader = body["key"].as_str().expect("key").to_string();
    let rows = collection_rows(&app).await;
    let decks = Deck::find().count(&app.state.db).await.unwrap();

    for (tool, arguments) in [
        (
            "import_collection",
            json!({ "content": LIST, "mode": "replace" }),
        ),
        (
            "import_deck",
            json!({ "provider": "moxfield", "content": LIST, "format": "text" }),
        ),
    ] {
        let message = tool_error(&call(&app, &reader, tool, arguments).await);
        assert!(message.contains("read-only"), "{tool}: {message}");
        assert!(message.contains("nothing was changed"), "{tool}: {message}");
    }
    assert_eq!(collection_rows(&app).await, rows);
    assert_eq!(Deck::find().count(&app.state.db).await.unwrap(), decks);
    assert_eq!(owned(&app, &reader, WHITE_SENTINEL).await, (0, 2));

    structured(&call(&app, &reader, "export_holdings", json!({})).await);
    structured(&call(&app, &reader, "export_deck", json!({ "deck_id": deck_id })).await);
    let job =
        app.state
            .imports
            .insert_for_test(user_id(&app, email).await, "mtg", JobStatus::Running);
    let polled = structured(&call(&app, &reader, "get_import_job", json!({ "job_id": job })).await);
    assert_eq!(polled["status"], "running");
    assert_eq!(polled["progress"]["fetched_rows"], 0);
}

// The `Import` class allows a burst of 10 per user and `Analytics` 30, each refilling over a
// minute (GCRA). A loaded machine may let a cell come back while a burst is spent, so the
// tests send until the first refusal and bound when it arrives.

#[tokio::test]
async fn the_imports_spend_the_import_budget_shared_with_rest() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-import-rate@example.com").await;

    // Malformed calls fail their shape checks before the charge.
    for _ in 0..12 {
        for arguments in [
            json!({}),
            json!({ "content": LIST, "provider": "archidekt" }),
        ] {
            let message = tool_error(&call(&app, &key, "import_collection", arguments).await);
            assert!(!message.contains("rate limited"), "{message}");
        }
        let message =
            tool_error(&call(&app, &key, "import_deck", json!({ "provider": "moxfield" })).await);
        assert!(!message.contains("rate limited"), "{message}");
    }

    // Five over REST, then MCP until refused.
    for i in 0..5 {
        let (status, body) = rest_paste(&app, &session, "merge", "1 Card One (dmb) 1\n").await;
        assert_eq!(status, StatusCode::OK, "REST import {i}: {body:?}");
    }
    let mut passed = 0;
    let refusal = loop {
        let result = call(
            &app,
            &key,
            "import_collection",
            json!({ "content": "1 Card One (dmb) 1\n" }),
        )
        .await;
        if result["isError"] == true {
            break tool_error(&result);
        }
        structured(&result);
        passed += 1;
        assert!(passed < 20, "the Import class never limited the tool");
    };
    assert!(
        (5..=7).contains(&passed),
        "{passed} MCP imports passed after five REST ones"
    );
    assert!(refusal.contains("rate limited"), "{refusal}");
    assert!(refusal.contains("10 calls a minute"), "{refusal}");
    assert!(refusal.contains("nothing was imported"), "{refusal}");
    // Exactly what the calls that passed added: the refused one imported nothing.
    assert_eq!(owned(&app, &key, WHITE_SENTINEL).await, (5 + passed, 0));

    // import_deck rides the same bucket: refused, and no deck made.
    let message = tool_error(
        &call(
            &app,
            &key,
            "import_deck",
            json!({ "provider": "moxfield", "content": "1 Card One (dmb) 1\n", "format": "text" }),
        )
        .await,
    );
    assert!(message.contains("no deck was created"), "{message}");
    assert_eq!(Deck::find().count(&app.state.db).await.unwrap(), 0);
    // And so does the REST paste.
    let (status, _) = rest_paste(&app, &session, "merge", "1 Card One (dmb) 1\n").await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    // General-class tools still answer, the export and the job poll included.
    structured(&call(&app, &key, "export_holdings", json!({})).await);
}

#[tokio::test]
async fn the_holdings_export_spends_the_analytics_budget() {
    let app = mcp_app().await;
    let (session, key) = deck_user(&app, "mcp-export-rate@example.com").await;
    for _ in 0..35 {
        let message = tool_error(&call(&app, &key, "export_holdings", json!({ "limit": 0 })).await);
        assert!(!message.contains("rate limited"), "{message}");
    }
    let mut passed = 0;
    let refusal = loop {
        let result = call(&app, &key, "export_holdings", json!({})).await;
        if result["isError"] == true {
            break tool_error(&result);
        }
        structured(&result);
        passed += 1;
        assert!(passed < 40, "the Analytics class never limited the tool");
    };
    assert!(
        (30..=32).contains(&passed),
        "{passed} exports passed a 30-a-minute class"
    );
    assert!(refusal.contains("nothing was exported"), "{refusal}");
    assert!(refusal.contains("30 calls a minute"), "{refusal}");
    // The REST export shares the bucket.
    let (status, _, _) = send_text(
        &app,
        get_with_bearer("/api/collection/mtg/cards/export", &session),
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    // The one-deck export rides General.
    let deck_id = new_deck(&app, &key, json!({ "name": "General" })).await;
    structured(&call(&app, &key, "export_deck", json!({ "deck_id": deck_id })).await);
}
