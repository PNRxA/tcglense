//! A spoken print from a paired life counter (`/api/life-devices/device/…/voice/…`) over the
//! real router, with a scripted model and a stand-in for ElevenLabs: when the routes exist and
//! how the device learns it, the one credential, whose games, that an account without a printer
//! spends nothing, that the caps are the account's own — whichever of its counters asks — and that
//! the token prints only what was proposed to that very device, once.

use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, IntoActiveModel, QueryFilter, sea_query::Expr,
};

use super::harness::*;
use super::life_devices::{PW, device_app, paired_device, reset_password};
use super::mcp::{API_RESOURCE, token_for, user_with_key};
use super::printer_slips::seed_art;
use super::printers::paired_printer;
use super::voice_table::{CLIP, DEVICE, Player, ROOMY, clip, proposes, table, table_with};
use crate::{
    entities::{
        card, paired_device as device_row,
        prelude::{Card, LifeDeviceProposal, PairedDevice, PrintJob},
        print_job,
    },
    life_devices::{PRINTED_PROPOSAL_RETENTION, PROPOSAL_TTL},
    print_assistant::{
        scripted::{Step, says},
        settings::DailyLimits,
        voice::MAX_AUDIO_BYTES,
    },
    printers::MAX_QUEUED_JOBS_PER_PRINTER,
    ratelimit::{StricterClass, charge_user_class},
    test_support::card_model,
};

/// One call to each of the three routes, as `bearer`.
fn voice_calls(bearer: &str) -> Vec<Request<Body>> {
    let game = format!("{DEVICE}/games/1/voice");
    let transcribe = format!("{game}/transcribe");
    let assist = format!("{game}/assist");
    let print = format!("{DEVICE}/voice/proposals/abc/print");
    let request = json!({ "request": "the monarch" });
    let confirm = json!({ "printer_id": 1, "copies": 1 });
    vec![
        clip(&transcribe, bearer, "audio/pcm", vec![0; CLIP]),
        json_with_bearer("POST", &assist, bearer, request),
        json_with_bearer("POST", &print, bearer, confirm),
    ]
}

#[tokio::test]
async fn the_routes_and_the_flag_come_with_the_assistant_and_not_without() {
    let voice_print = async |app: &TestApp, token: &str| {
        let games = get_with_bearer(&format!("{DEVICE}/games"), token);
        let (status, _, listed) = send(app, games).await;
        assert_eq!(status, StatusCode::OK);
        listed["voice_print"].clone()
    };
    let absent = async |app: &TestApp, bearer: &str| {
        for request in voice_calls(bearer) {
            let uri = request.uri().clone();
            let (status, _, _) = send(app, request).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
        }
    };

    // Devices and printers, but no assistant (which needs both, or the server doesn't start:
    // `print_assistant::settings`).
    let app = device_app().await;
    let (session, _) = register(&app, "none@example.com", PW).await;
    let (_, token) = paired_device(&app, &session, "198.51.103.1").await;
    assert_eq!(voice_print(&app, &token).await, json!(false));
    absent(&app, &token).await;

    // With it.
    let table = table().await;
    let player = table.player("all@example.com", "198.51.103.3").await;
    assert_eq!(voice_print(&table.app, &player.token).await, json!(true));
}

#[tokio::test]
async fn only_a_life_counters_token_is_taken() {
    let table = table_with(Vec::new(), ROOMY, true).await;
    let app = &table.app;
    let (session, key) = user_with_key(app, "creds@example.com", "read_write").await;
    let (_, api_token) = token_for(app, &session, "read write", API_RESOURCE).await;
    let (_, mcp_token) =
        token_for(app, &session, "read write", "https://sitemap.test/api/mcp").await;
    let (_, printer_token) = paired_printer(app, &session, "198.51.103.4").await;
    let unknown = format!("tcgd_{}", "0".repeat(64));
    for credential in [
        &session,
        &key,
        &api_token,
        &mcp_token,
        &printer_token,
        &unknown,
    ] {
        for request in voice_calls(credential) {
            let uri = request.uri().clone();
            let (status, _, _) = send(app, request).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{uri}");
        }
    }
    assert_eq!(table.upstream.calls(), 0);
    assert!(table.script.requests().is_empty());
}

#[tokio::test]
async fn a_spoken_request_becomes_a_print() {
    let table = table().await;
    let app = &table.app;
    let player = table.player("speak@example.com", "198.51.103.6").await;
    let (old, _) = paired_printer(app, &player.session, "198.51.103.7").await;
    let (kitchen, printer_token) = paired_printer(app, &player.session, "198.51.103.8").await;
    // The second printer is the one that is on.
    let next = get_with_bearer("/api/printers/device/jobs/next", &printer_token);
    assert_eq!(send(app, next).await.0, StatusCode::OK);
    card::Model {
        external_id: "tok-human".into(),
        name: "Human".into(),
        set_code: "tmom".into(),
        collector_number: "1".into(),
        type_line: Some("Token Creature — Human".into()),
        power: Some("1".into()),
        toughness: Some("1".into()),
        image_art_crop: None,
        ..card_model(900_200)
    }
    .into_active_model()
    .insert(&app.state.db)
    .await
    .unwrap();

    table.upstream.hears("print a human token");
    let (status, headers, heard) = table.say(&player.token, player.game).await;
    assert_eq!(status, StatusCode::OK, "{heard:?}");
    assert_eq!(heard, json!({ "text": "print a human token" }));
    assert_eq!(cache_control(&headers), Some("no-store"));
    let sent = ("file_format".to_string(), "pcm_s16le_16".to_string());
    assert!(table.upstream.fields().contains(&sent));

    table.script.push(proposes(
        json!([{ "card_id": "tok-human", "copies": 3 }, { "helper": "monarch" }]),
    ));
    let (status, headers, answer) = table.ask(&player.token, player.game).await;
    assert_eq!(status, StatusCode::OK, "{answer:?}");
    assert_eq!(cache_control(&headers), Some("no-store"));
    let ids: Vec<&str> = answer["proposals"]
        .as_array()
        .unwrap()
        .iter()
        .map(|proposal| proposal["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        answer,
        json!({
            "message": "Here you go.",
            "printers": [
                { "id": kitchen, "name": answer["printers"][0]["name"], "online": true },
                { "id": old, "name": answer["printers"][1]["name"], "online": false }
            ],
            "proposals": [
                {
                    "id": ids[0],
                    "title": "Human",
                    "detail": "Token Creature - Human 1/1 (TMOM 1)",
                    "copies": 3
                },
                {
                    "id": ids[1],
                    "title": "The Monarch",
                    "detail": "Draw at your end step; combat damage to you takes the crown.",
                    "copies": 1
                }
            ]
        })
    );
    assert!(ids.iter().all(|id| {
        (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric())
    }));
    // The seats of the game went with it, and nothing has printed.
    let opening = table.script.requests()[0]["messages"][0]["content"].to_string();
    assert!(opening.contains("Player 2"), "{opening}");
    assert!(table.jobs().await.is_empty());
    // What was asked is nowhere in what is kept.
    let rows = LifeDeviceProposal::find().all(&app.state.db).await.unwrap();
    assert!(!format!("{rows:?}").contains("print the monarch"));

    // The person may change the copies.
    let (status, printed) = table.print(&player.token, ids[0], kitchen, 2).await;
    assert_eq!(status, StatusCode::OK, "{printed:?}");
    let jobs = table.jobs().await;
    assert_eq!(jobs.len(), 1);
    assert_eq!(printed, json!({ "duplicate": false, "job_id": jobs[0].id }));
    assert_eq!(i64::from(jobs[0].printer_id), kitchen);
    assert_eq!(jobs[0].card_id.as_deref(), Some("tok-human"));
    assert_eq!((jobs[0].title.as_str(), jobs[0].copies), ("Human", 2));
    let (status, printed) = table.print(&player.token, ids[1], old, 1).await;
    assert_eq!(status, StatusCode::OK, "{printed:?}");
    let jobs = table.jobs().await;
    assert_eq!((jobs.len(), jobs[1].title.as_str()), (2, "The Monarch"));
}

/// A custom token's art goes from the model's answer into the stored proposal and onto the paper.
#[tokio::test]
async fn a_spoken_custom_token_keeps_its_art() {
    let table = table().await;
    let app = &table.app;
    let player = table
        .player("spoken-art@example.com", "198.51.103.60")
        .await;
    let (printer, printer_token) = paired_printer(app, &player.session, "198.51.103.61").await;
    seed_art(app, 910_020, "slip-art-voice", |card| card).await;
    // A made-up card is the model's to correct.
    let custom = |art: &str| json!([{ "custom": { "name": "Beast", "art_card_id": art } }]);
    table.script.push(proposes(custom("made-up")));
    // One token twice, alike but for the art.
    seed_art(app, 910_021, "slip-art-voice-too", |card| card::Model {
        collector_number: "175".into(),
        ..card
    })
    .await;
    let mut both = custom("slip-art-voice");
    let other = custom("slip-art-voice-too")[0].take();
    both.as_array_mut().unwrap().push(other);
    table.script.push(proposes(both));
    let (status, _, answer) = table.ask(&player.token, player.game).await;
    assert_eq!(status, StatusCode::OK, "{answer:?}");
    let refused = table.script.results(0);
    assert!(
        refused[0].1 && refused[0].0.contains("made-up"),
        "{refused:?}"
    );
    assert_eq!(answer["proposals"].as_array().map(Vec::len), Some(2));
    assert_eq!(
        answer["proposals"][0]["title"],
        answer["proposals"][1]["title"]
    );
    assert_eq!(
        answer["proposals"][0]["detail"],
        "(art: Garruk's Packleader M11 #174)"
    );
    assert_eq!(
        answer["proposals"][1]["detail"],
        "(art: Garruk's Packleader M11 #175)"
    );
    let id = answer["proposals"][0]["id"].as_str().unwrap();
    let (status, printed) = table.print(&player.token, id, printer, 1).await;
    assert_eq!(status, StatusCode::OK, "{printed:?}");

    let (_, _, shown) = send(
        app,
        json_with_bearer(
            "POST",
            "/api/printers/slips/preview",
            &player.session,
            json!({ "custom": { "name": "Beast", "art": { "card_id": "slip-art-voice" } } }),
        ),
    )
    .await;
    assert_eq!(shown["render"]["missing_art"], json!(0));
    let (_, bytes) = super::printer_print::device_takes(app, &printer_token).await;
    use base64::Engine;
    assert_eq!(
        base64::engine::general_purpose::STANDARD.encode(bytes),
        shown["raster"].as_str().expect("raster")
    );
}

#[tokio::test]
async fn an_answer_in_words_proposes_nothing() {
    let table = table_with(vec![says("Nothing like that.")], ROOMY, false).await;
    let player = table.player("words@example.com", "198.51.103.9").await;
    paired_printer(&table.app, &player.session, "198.51.103.10").await;
    let (status, _, answer) = table.ask(&player.token, player.game).await;
    assert_eq!(status, StatusCode::OK, "{answer:?}");
    assert_eq!(answer["message"], "Nothing like that.");
    assert_eq!(answer["proposals"], json!([]));
    assert_eq!(answer["printers"].as_array().unwrap().len(), 1);
    assert_eq!(table.remembered().await, 0);
}

#[tokio::test]
async fn without_a_printer_nothing_is_spent() {
    let one = DailyLimits {
        per_user: 1,
        total: 1,
    };
    let table = table_with(vec![says("Hello.")], one, false).await;
    let player = table.player("paperless@example.com", "198.51.103.11").await;
    for _ in 0..3 {
        let (heard, _, said) = table.say(&player.token, player.game).await;
        let (asked, _, refused) = table.ask(&player.token, player.game).await;
        for (status, body) in [(heard, said), (asked, refused)] {
            assert_eq!(status, StatusCode::CONFLICT, "{body:?}");
            assert_eq!(body["code"], "no_printer");
        }
    }
    assert_eq!(table.upstream.calls(), 0);
    assert!(table.script.requests().is_empty());
    // The one request a day of each kind is still there.
    paired_printer(&table.app, &player.session, "198.51.103.12").await;
    let (status, _, _) = table.say(&player.token, player.game).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, _) = table.ask(&player.token, player.game).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn the_caps_are_the_accounts_whichever_counter_asks() {
    let two = DailyLimits {
        per_user: 2,
        total: 10,
    };
    let table = table_with(vec![says("One."), says("Two.")], two, false).await;
    let player = table
        .printing_player("caps@example.com", "198.51.103.13")
        .await;
    let (_, second) = paired_device(&table.app, &player.session, "198.51.103.14").await;

    // One request from each counter: that was the day, for both.
    for token in [&player.token, &second] {
        let (status, _, _) = table.ask(token, player.game).await;
        assert_eq!(status, StatusCode::OK);
    }
    for token in [&player.token, &second] {
        let (status, headers, refused) = table.ask(token, player.game).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{refused:?}");
        assert!(headers.contains_key("retry-after"));
    }
    assert_eq!(table.script.requests().len(), 2);

    // Voice has its own count, shared the same way.
    for token in [&player.token, &second] {
        let (status, _, _) = table.say(token, player.game).await;
        assert_eq!(status, StatusCode::OK);
    }
    for token in [&player.token, &second] {
        let (status, headers, _) = table.say(token, player.game).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
        assert!(headers.contains_key("retry-after"));
    }
    assert_eq!(table.upstream.calls(), 2);
}

#[tokio::test]
async fn an_account_has_one_request_running_whichever_counter_asks() {
    let table = table_with(vec![Step::Hang], ROOMY, false).await;
    let player = table
        .printing_player("twice@example.com", "198.51.103.15")
        .await;
    let (_, second) = paired_device(&table.app, &player.session, "198.51.103.16").await;
    tokio::select! {
        _ = table.ask(&second, player.game) => panic!("the model never answers"),
        () = async {
            while table.script.requests().is_empty() {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
            let (status, _, _) = table.ask(&player.token, player.game).await;
            assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        } => {}
    }
    // The first counter's request was dropped with its turn: the other may ask.
    table.script.push(says("Here."));
    let (status, _, _) = table.ask(&player.token, player.game).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn a_bad_body_costs_nothing() {
    let one = DailyLimits {
        per_user: 1,
        total: 1,
    };
    let table = table_with(vec![says("Nothing fits.")], one, false).await;
    let app = &table.app;
    let player = table.player("shape@example.com", "198.51.103.17").await;
    paired_printer(app, &player.session, "198.51.103.18").await;
    let uri = format!("{DEVICE}/games/{}/voice/transcribe", player.game);
    for (content_type, bytes, expected) in [
        ("audio/webm", CLIP, StatusCode::UNSUPPORTED_MEDIA_TYPE),
        ("audio/mpeg", CLIP, StatusCode::UNSUPPORTED_MEDIA_TYPE),
        ("application/json", 2, StatusCode::UNSUPPORTED_MEDIA_TYPE),
        (
            "audio/pcm; rate=8000",
            CLIP,
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
        ),
        ("audio/pcm", 0, StatusCode::UNPROCESSABLE_ENTITY),
        ("audio/pcm", 3_198, StatusCode::UNPROCESSABLE_ENTITY),
        ("audio/pcm", CLIP + 1, StatusCode::UNPROCESSABLE_ENTITY),
        (
            "audio/pcm",
            MAX_AUDIO_BYTES + 1,
            StatusCode::PAYLOAD_TOO_LARGE,
        ),
    ] {
        let request = clip(&uri, &player.token, content_type, vec![0; bytes]);
        let (status, _, refused) = send(app, request).await;
        assert_eq!(status, expected, "{content_type} {bytes}: {refused:?}");
        assert!(refused["error"].is_string());
    }
    assert_eq!(table.upstream.calls(), 0);
    // The one clip of the day is still there.
    let largest = clip(&uri, &player.token, "audio/pcm", vec![0; MAX_AUDIO_BYTES]);
    assert_eq!(send(app, largest).await.0, StatusCode::OK);

    let path = format!("/games/{}/voice/assist", player.game);
    for body in [
        json!({ "request": " \n " }),
        json!({ "request": "x".repeat(501) }),
        json!({}),
    ] {
        let (status, _, _) = table.post(&path, &player.token, body).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }
    let huge = json!({ "request": "x".repeat(20_000) });
    let (status, _, _) = table.post(&path, &player.token, huge).await;
    assert!(status.is_client_error());
    assert!(table.script.requests().is_empty());
    // And so is the one request.
    let longest = "é".repeat(500);
    let (status, _, answer) = table.ask_for(&player.token, player.game, &longest).await;
    assert_eq!(status, StatusCode::OK, "{answer:?}");
    assert_eq!(answer["message"], "Nothing fits.");
}

#[tokio::test]
async fn a_game_or_a_proposal_that_is_not_the_devices_does_not_exist() {
    let table = table().await;
    let app = &table.app;
    let ann = table.player("ann@example.com", "198.51.103.19").await;
    let mal = table.player("mal@example.com", "198.51.103.20").await;
    let (ann_printer, _) = paired_printer(app, &ann.session, "198.51.103.21").await;
    let (mal_printer, _) = paired_printer(app, &mal.session, "198.51.103.22").await;
    for game in [ann.game, 999_999] {
        let (heard, _, _) = table.say(&mal.token, game).await;
        let (asked, _, _) = table.ask(&mal.token, game).await;
        assert_eq!(
            (heard, asked),
            (StatusCode::NOT_FOUND, StatusCode::NOT_FOUND)
        );
    }
    assert_eq!(table.upstream.calls(), 0);
    assert!(table.script.requests().is_empty());

    // Ann's proposal is hers on the counter it was made to: not Mal's, nor her own second one.
    let proposal = table.monarch(&ann).await;
    let (_, second) = paired_device(app, &ann.session, "198.51.103.23").await;
    for (token, id, printer) in [
        (&mal.token, proposal.as_str(), mal_printer),
        (&second, proposal.as_str(), ann_printer),
        (&ann.token, "made-up", ann_printer),
    ] {
        let (status, refused) = table.print(token, id, printer, 1).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(refused["code"], "proposal_expired");
    }
    // Nor does it print on someone else's printer — and may still be printed after.
    for printer in [mal_printer, 999_999] {
        let (status, refused) = table.print(&ann.token, &proposal, printer, 1).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(refused.get("code").is_none(), "{refused:?}");
    }
    assert!(table.jobs().await.is_empty());
    let (status, _) = table.print(&ann.token, &proposal, ann_printer, 1).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn a_proposal_prints_exactly_once() {
    let table = table().await;
    let app = &table.app;
    let player = table.player("once@example.com", "198.51.103.26").await;
    let (printer, _) = paired_printer(app, &player.session, "198.51.103.27").await;
    let (other, _) = paired_printer(app, &player.session, "198.51.103.28").await;
    let proposal = table.monarch(&player).await;

    // At once, on either printer.
    let attempts = (0..6).map(|n| {
        let printer = if n % 2 == 0 { printer } else { other };
        table.print(&player.token, &proposal, printer, 1)
    });
    let answers = futures_util::future::join_all(attempts).await;
    let jobs = table.jobs().await;
    assert_eq!(jobs.len(), 1);
    assert!(
        answers
            .iter()
            .all(|(status, body)| *status == StatusCode::OK && body["job_id"] == jobs[0].id),
        "{answers:?}"
    );
    let first = answers
        .iter()
        .filter(|(_, body)| body["duplicate"] == false);
    assert_eq!(first.count(), 1);

    // Later, whatever it names, with the account's print budget used up, and past the ten
    // minutes: the same job, and nothing queued.
    let (_, _, me) = send(app, get_with_bearer("/api/auth/me", &player.session)).await;
    let user_id = i32::try_from(me["user"]["id"].as_i64().unwrap()).unwrap();
    while charge_user_class(&app.state, StricterClass::Import, user_id)
        .await
        .is_ok()
    {}
    table.age(PROPOSAL_TTL * 2).await;
    crate::devices::prune::run(&app.state.db).await.unwrap();
    for (printer, copies) in [(printer, 1), (other, 9), (999_999, 77)] {
        let (status, repeat) = table.print(&player.token, &proposal, printer, copies).await;
        assert_eq!(status, StatusCode::OK, "{repeat:?}");
        assert_eq!(repeat, json!({ "duplicate": true, "job_id": jobs[0].id }));
    }
    assert_eq!(table.jobs().await.len(), 1);
}

#[tokio::test]
async fn a_failed_print_can_be_tried_again() {
    let table = table().await;
    let app = &table.app;
    let player = table.player("retry@example.com", "198.51.103.29").await;
    let (printer, _) = paired_printer(app, &player.session, "198.51.103.30").await;
    card::Model {
        external_id: "tok-gone".into(),
        name: "Gone".into(),
        ..card_model(900_201)
    }
    .into_active_model()
    .insert(&app.state.db)
    .await
    .unwrap();
    table
        .script
        .push(proposes(json!([{ "card_id": "tok-gone" }])));
    let (_, _, answer) = table.ask(&player.token, player.game).await;
    let proposal = answer["proposals"][0]["id"].as_str().unwrap();

    for copies in [0, 11] {
        let (status, _) = table.print(&player.token, proposal, printer, copies).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }
    // A full queue.
    let row = |n: u64| print_job::ActiveModel {
        printer_id: sea_orm::Set(i32::try_from(printer).unwrap()),
        title: sea_orm::Set(format!("waiting {n}")),
        status: sea_orm::Set("queued".into()),
        copies: sea_orm::Set(1),
        width: sea_orm::Set(384),
        height: sea_orm::Set(1),
        created_at: sea_orm::Set(chrono::Utc::now()),
        ..Default::default()
    };
    let owner = PairedDevice::find_by_id(i32::try_from(printer).unwrap())
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap()
        .user_id;
    for n in 0..MAX_QUEUED_JOBS_PER_PRINTER {
        let mut row = row(n);
        row.user_id = sea_orm::Set(owner);
        row.insert(&app.state.db).await.unwrap();
    }
    let (status, _) = table.print(&player.token, proposal, printer, 1).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    PrintJob::delete_many().exec(&app.state.db).await.unwrap();

    // A card the renderer can't find.
    let rename = |from: &'static str, to: &'static str| {
        Card::update_many()
            .col_expr(card::Column::ExternalId, Expr::value(to))
            .filter(card::Column::ExternalId.eq(from))
            .exec(&app.state.db)
    };
    rename("tok-gone", "elsewhere").await.unwrap();
    let (status, _) = table.print(&player.token, proposal, printer, 1).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    rename("elsewhere", "tok-gone").await.unwrap();
    assert!(table.jobs().await.is_empty());

    let (status, printed) = table.print(&player.token, proposal, printer, 1).await;
    assert_eq!(status, StatusCode::OK, "{printed:?}");
    assert_eq!(printed["duplicate"], false);
    assert_eq!(table.jobs().await.len(), 1);
}

/// Printing costs the account's Import budget here as it does everywhere else.
#[tokio::test]
async fn a_print_draws_on_the_print_budget() {
    let table = table().await;
    let app = &table.app;
    let player = table.player("budget@example.com", "198.51.103.31").await;
    let (printer, _) = paired_printer(app, &player.session, "198.51.103.32").await;
    let proposal = table.monarch(&player).await;
    let (_, _, me) = send(app, get_with_bearer("/api/auth/me", &player.session)).await;
    let user_id = i32::try_from(me["user"]["id"].as_i64().unwrap()).unwrap();
    while charge_user_class(&app.state, StricterClass::Import, user_id)
        .await
        .is_ok()
    {}
    let path = format!("/voice/proposals/{proposal}/print");
    let body = json!({ "printer_id": printer, "copies": 1 });
    let (status, headers, refused) = table.post(&path, &player.token, body).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{refused:?}");
    assert!(headers.contains_key("retry-after"));
    assert!(table.jobs().await.is_empty());
}

#[tokio::test]
async fn a_proposal_lasts_ten_minutes() {
    let table = table().await;
    let app = &table.app;
    let player = table.player("late@example.com", "198.51.103.33").await;
    let (printer, _) = paired_printer(app, &player.session, "198.51.103.34").await;
    let printed = table.monarch(&player).await;
    let late = table.monarch(&player).await;
    table.age(PROPOSAL_TTL - chrono::Duration::minutes(1)).await;
    let (status, _) = table.print(&player.token, &printed, printer, 1).await;
    assert_eq!(status, StatusCode::OK);

    // Judged on read: no prune has run.
    table.age(PROPOSAL_TTL).await;
    let (status, refused) = table.print(&player.token, &late, printer, 1).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(refused["code"], "proposal_expired");
    assert_eq!(table.jobs().await.len(), 1);

    // The prune takes the unprinted one now, and the printed one when its job's day is over.
    let pruned = crate::devices::prune::run(&app.state.db).await.unwrap();
    assert_eq!(pruned.life_proposals_deleted, 1);
    table.age(PRINTED_PROPOSAL_RETENTION).await;
    let pruned = crate::devices::prune::run(&app.state.db).await.unwrap();
    assert_eq!(pruned.life_proposals_deleted, 1);
    assert_eq!(table.remembered().await, 0);
}

#[tokio::test]
async fn unpairing_and_a_password_reset_forget_the_proposals() {
    let table = table().await;
    let app = &table.app;
    let player = table.player("forget@example.com", "198.51.103.35").await;
    let (printer, _) = paired_printer(app, &player.session, "198.51.103.36").await;
    let proposal = table.monarch(&player).await;
    assert_eq!(table.remembered().await, 1);
    let counter = PairedDevice::find()
        .filter(device_row::Column::Kind.eq("life_counter"))
        .one(&app.state.db)
        .await
        .unwrap()
        .unwrap();
    let uri = format!("/api/life-devices/{}", counter.id);
    let unpair = json_with_bearer("DELETE", &uri, &player.session, json!(null));
    assert_eq!(send(app, unpair).await.0, StatusCode::NO_CONTENT);
    assert_eq!(table.remembered().await, 0);
    let (status, _) = table.print(&player.token, &proposal, printer, 1).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (_, token) = paired_device(app, &player.session, "198.51.103.37").await;
    let player = Player { token, ..player };
    let proposal = table.monarch(&player).await;
    reset_password(app, "forget@example.com").await;
    assert_eq!(table.remembered().await, 0);
    let (status, _) = table.print(&player.token, &proposal, printer, 1).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(table.jobs().await.is_empty());
}

/// Asking and printing are nothing the game shows: its `version`, and its shape, stay put.
#[tokio::test]
async fn the_game_does_not_change() {
    let table = table().await;
    let app = &table.app;
    let player = table.player("still@example.com", "198.51.103.38").await;
    let (printer, _) = paired_printer(app, &player.session, "198.51.103.39").await;
    let listed = async || {
        let games = get_with_bearer(&format!("{DEVICE}/games"), &player.token);
        send(app, games).await.2
    };
    let before = listed().await;
    let game = &before["games"][0];
    assert_eq!(before["voice_print"], true);
    assert!(game.get("voice_print").is_none());
    table.say(&player.token, player.game).await;
    let proposal = table.monarch(&player).await;
    let (status, _) = table.print(&player.token, &proposal, printer, 1).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(listed().await, before);
}

#[tokio::test]
async fn the_voice_routes_have_their_own_per_ip_class() {
    let table = table().await;
    let player = table.player("ip@example.com", "198.51.103.40").await;
    let from = |path: &str| {
        let body = json!({ "printer_id": 1, "copies": 1 });
        let uri = format!("{DEVICE}{path}");
        let mut request = json_with_bearer("POST", &uri, &player.token, body);
        let ip = "203.0.113.200".parse().unwrap();
        request.headers_mut().insert("x-forwarded-for", ip);
        request
    };
    let print = "/voice/proposals/made-up/print";
    let mut refused = None;
    // Thirty at once; a slow run may earn a few back.
    for _ in 0..60 {
        let (status, headers, _) = send(&table.app, from(print)).await;
        if status == StatusCode::TOO_MANY_REQUESTS {
            refused = Some(headers);
            break;
        }
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    let headers = refused.expect("the class ran out");
    assert!(headers.contains_key("retry-after"));
    // The game routes from the same address are untouched.
    let game = format!("/games/{}/players/1/life", player.game);
    assert_ne!(
        send(&table.app, from(&game)).await.0,
        StatusCode::TOO_MANY_REQUESTS
    );
}

/// Races the in-memory fixture's single connection can't hold.
#[tokio::test]
async fn confirmations_racing_over_two_printers_queue_one_job() {
    let (db, path) = concurrent_sqlite_db("proposals").await;
    crate::life_devices::proposals::checks::check(&db).await;
    db.close().await.expect("close");
    remove_sqlite_files(&path);
}
