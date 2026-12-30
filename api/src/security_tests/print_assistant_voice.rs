//! Speech to text for a spoken print (`ELEVENLABS_API_KEY`): a paired life counter's
//! `…/voice/transcribe` over the real router, with a local stand-in for ElevenLabs — what goes
//! upstream, its own spend caps, the words it listens for, and what a failure there says. The
//! route's credential and the clip's shape are `super::life_device_voice`'s.

use super::harness::*;
use super::voice_table::{CLIP, ROOMY, game_with_deck, table, table_with_limits, treasure_deck};
use crate::{
    print_assistant::settings::DailyLimits,
    ratelimit::{StricterClass, charge_user_class},
};

/// Where a test's first player pairs from.
const IP: &str = "198.51.102.1";

#[tokio::test]
async fn it_answers_the_words_and_sends_only_the_clip() {
    let table = table().await;
    let upstream = &table.upstream;
    let player = table.printing_player("voice@example.com", IP).await;
    upstream.hears(" two\ntreasures,\u{202e} please. ");
    let (status, headers, answer) = table.say(&player.token, player.game).await;
    assert_eq!(status, StatusCode::OK, "{answer:?}");
    assert_eq!(answer, json!({ "text": "two treasures, please." }));
    assert_eq!(cache_control(&headers), Some("no-store"));

    assert_eq!(upstream.seen.lock().unwrap()[0].0, "test-voice-key");
    let mut fields = upstream.fields();
    fields.retain(|(name, _)| name != "keyterms");
    let silence = "\0".repeat(CLIP);
    let expected = [
        ("model_id", "test-stt"),
        ("tag_audio_events", "false"),
        ("diarize", "false"),
        ("timestamps_granularity", "none"),
        ("file_format", "pcm_s16le_16"),
        ("file", silence.as_str()),
    ];
    let expected = expected.map(|(name, value)| (name.to_string(), value.to_string()));
    assert_eq!(fields, expected);
}

#[tokio::test]
async fn voice_has_its_own_daily_caps() {
    let limits = DailyLimits {
        per_user: 1,
        total: 2,
    };
    let table = table_with_limits(Vec::new(), ROOMY, limits, false).await;
    let ann = table.printing_player("ann@example.com", IP).await;
    let ben = table
        .printing_player("ben@example.com", "198.51.102.2")
        .await;
    let cat = table
        .printing_player("cat@example.com", "198.51.102.3")
        .await;
    assert_eq!(table.say(&ann.token, ann.game).await.0, StatusCode::OK);
    let (status, headers, refused) = table.say(&ann.token, ann.game).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert!(headers.contains_key("retry-after"));
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("voice requests")
    );
    assert_eq!(table.say(&ben.token, ben.game).await.0, StatusCode::OK);
    assert_eq!(
        table.say(&cat.token, cat.game).await.0,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(table.upstream.calls(), 2);
}

/// The clip listens for the tokens of the decks at the table, read as the device's owner.
#[tokio::test]
async fn the_game_gives_words_to_listen_for() {
    let table = table().await;
    let (app, upstream) = (&table.app, &table.upstream);
    let ann = table.printing_player("ann@example.com", IP).await;
    let mal = table
        .printing_player("mal@example.com", "198.51.102.2")
        .await;
    let deck_id = treasure_deck(app, &ann.session, "Prosper").await;
    let game = game_with_deck(app, &ann.session, deck_id).await;

    assert_eq!(table.say(&mal.token, game).await.0, StatusCode::NOT_FOUND);
    assert_eq!(upstream.calls(), 0);

    assert_eq!(table.say(&ann.token, game).await.0, StatusCode::OK);
    let terms: Vec<String> = upstream
        .fields()
        .into_iter()
        .filter(|(name, _)| name == "keyterms")
        .map(|(_, value)| value)
        .collect();
    assert!(terms.contains(&"Treasure".to_string()), "{terms:?}");
    assert!(terms.contains(&"The Monarch".to_string()), "{terms:?}");

    // Reading a deck's tokens spends the analytics budget, as on the deck page. With none
    // left the clip is still heard, without that deck's words.
    let (_, _, me) = send(app, get_with_bearer("/api/auth/me", &ann.session)).await;
    let user_id = i32::try_from(me["user"]["id"].as_i64().unwrap()).unwrap();
    let analytics = || charge_user_class(&app.state, StricterClass::Analytics, user_id);
    let mut without = false;
    // One read is earned back every two seconds, which a stalled run may straddle.
    for _ in 0..3 {
        while analytics().await.is_ok() {}
        assert_eq!(table.say(&ann.token, game).await.0, StatusCode::OK);
        let fields = upstream.fields();
        let listened_for = |term: &str| fields.iter().any(|(_, value)| value == term);
        assert!(listened_for("The Monarch"), "{fields:?}");
        without = !listened_for("Treasure");
        if without {
            break;
        }
    }
    assert!(without, "the deck was read with no budget left");
}

#[tokio::test]
async fn an_upstream_failure_says_only_what_helps() {
    let table = table().await;
    let upstream = &table.upstream;
    let first = table.printing_player("down@example.com", IP).await;
    let secret = r#"{"detail":"upstream says: quota of key test-voice-key"}"#;
    // Spread over accounts: each has five clips a minute.
    let second = table
        .printing_player("down2@example.com", "198.51.102.2")
        .await;
    for (index, (status, body, expected)) in [
        (
            StatusCode::UNAUTHORIZED,
            secret,
            StatusCode::SERVICE_UNAVAILABLE,
        ),
        (
            StatusCode::TOO_MANY_REQUESTS,
            secret,
            StatusCode::SERVICE_UNAVAILABLE,
        ),
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            secret,
            StatusCode::SERVICE_UNAVAILABLE,
        ),
        // A redirect is not followed: the key and the clip go to one host. (A 303, which a
        // client that follows would repeat as a GET, key and all.)
        (
            StatusCode::SEE_OTHER,
            secret,
            StatusCode::SERVICE_UNAVAILABLE,
        ),
        (StatusCode::OK, "<html>", StatusCode::SERVICE_UNAVAILABLE),
        (
            StatusCode::BAD_REQUEST,
            secret,
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            StatusCode::OK,
            r#"{"text":" "}"#,
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            StatusCode::OK,
            r#"{"text":"..."}"#,
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        upstream.answers(status, body);
        let speaker = if index < 4 { &first } else { &second };
        let (got, _, refused) = table.say(&speaker.token, speaker.game).await;
        assert_eq!(got, expected, "{status} {body}");
        assert!(
            !refused.to_string().contains("upstream says"),
            "{refused:?}"
        );
        assert!(!refused.to_string().contains("test-voice-key"));
    }
    assert_eq!(upstream.calls(), 8);
    assert_eq!(*upstream.redirected.lock().unwrap(), 0);
}
