//! Voice for the print assistant (`ELEVENLABS_API_KEY`): `POST …/assist/transcribe` over the
//! real router, with a local stand-in for ElevenLabs — its gate, who may call it, what bodies
//! it takes, its own spend caps, whose game it reads, and what goes upstream.

use std::sync::{Arc, Mutex};

use axum::{
    extract::State,
    routing::{any, post},
};

use super::harness::*;
use super::mcp::user_with_key;
use super::print_assistant::{ASSIST, ROOMY, Setup, assistant_app, game_with_deck, treasure_deck};
use super::printers::PW;
use crate::{
    print_assistant::{
        settings::DailyLimits,
        voice::{MAX_AUDIO_BYTES, audio::MAX_COMPRESSED_BYTES},
    },
    ratelimit::{StricterClass, charge_user_class},
};

const TRANSCRIBE: &str = "/api/printers/assist/transcribe";

/// ElevenLabs' stand-in: answers `status` + `answer`, keeps what it was sent.
#[derive(Clone)]
pub(super) struct Upstream {
    pub url: String,
    answer: Arc<Mutex<(StatusCode, String)>>,
    /// Each request's key header and body (lossily, as text).
    seen: Arc<Mutex<Vec<(String, String)>>>,
    /// Requests to where every answer's `Location` points.
    redirected: Arc<Mutex<usize>>,
}

impl Upstream {
    pub async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let upstream = Self {
            url: format!(
                "http://{}/v1/speech-to-text",
                listener.local_addr().unwrap()
            ),
            answer: Arc::new(Mutex::new((StatusCode::OK, String::new()))),
            seen: Arc::default(),
            redirected: Arc::default(),
        };
        let app = Router::new()
            .route("/v1/speech-to-text", post(Self::handle))
            .route("/elsewhere", any(Self::elsewhere))
            .with_state(upstream.clone());
        tokio::spawn(async move { axum::serve(listener, app).await });
        upstream.hears("two treasures");
        upstream
    }

    async fn handle(
        State(upstream): State<Upstream>,
        headers: HeaderMap,
        body: axum::body::Bytes,
    ) -> (StatusCode, [(&'static str, &'static str); 1], String) {
        let key = headers["xi-api-key"].to_str().unwrap().to_string();
        let body = String::from_utf8_lossy(&body).into_owned();
        upstream.seen.lock().unwrap().push((key, body));
        let (status, answer) = upstream.answer.lock().unwrap().clone();
        (status, [("location", "/elsewhere")], answer)
    }

    /// Where a followed redirect would land, with a transcript to be taken in by.
    async fn elsewhere(State(upstream): State<Upstream>) -> &'static str {
        *upstream.redirected.lock().unwrap() += 1;
        r#"{"text":"followed"}"#
    }

    pub fn answers(&self, status: StatusCode, body: &str) {
        *self.answer.lock().unwrap() = (status, body.to_string());
    }

    pub fn hears(&self, text: &str) {
        let body = json!({ "text": text, "language_code": "eng", "words": [] });
        self.answers(StatusCode::OK, &body.to_string());
    }

    pub fn calls(&self) -> usize {
        self.seen.lock().unwrap().len()
    }

    /// The last request's form fields, in order: `(name, value)`.
    pub fn fields(&self) -> Vec<(String, String)> {
        let (_, body) = self.seen.lock().unwrap().last().unwrap().clone();
        body.split("form-data; name=\"")
            .skip(1)
            .map(|part| {
                let (name, rest) = part.split_once('"').unwrap();
                let value = rest.split_once("\r\n\r\n").unwrap().1;
                let value = value.split("\r\n--").next().unwrap();
                (name.to_string(), value.to_string())
            })
            .collect()
    }
}

async fn voice_app(limits: DailyLimits, mcp: bool) -> (TestApp, Upstream) {
    let upstream = Upstream::start().await;
    let (app, script) = assistant_app(Setup {
        voice: Some((upstream.url.clone(), limits)),
        mcp,
        ..Setup::default()
    })
    .await;
    assert!(script.requests().is_empty());
    (app, upstream)
}

pub(super) fn clip(uri: &str, bearer: &str, content_type: &str, audio: Vec<u8>) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(uri)
        .header(AUTHORIZATION, format!("Bearer {bearer}"))
        .header(CONTENT_TYPE, content_type)
        .body(Body::from(audio))
        .unwrap()
}

async fn say(app: &TestApp, bearer: &str) -> (StatusCode, HeaderMap, Value) {
    let request = clip(
        TRANSCRIBE,
        bearer,
        "audio/webm;codecs=opus",
        b"opus".to_vec(),
    );
    send(app, request).await
}

#[tokio::test]
async fn without_a_voice_key_only_text_works() {
    let (app, _) = assistant_app(Setup {
        steps: vec![crate::print_assistant::scripted::says("Hi.")],
        ..Setup::default()
    })
    .await;
    let (session, _) = register(&app, "text@example.com", PW).await;
    assert_eq!(say(&app, &session).await.0, StatusCode::NOT_FOUND);
    let body = json!({ "request": "a treasure" });
    let (status, _, _) = send(&app, json_with_bearer("POST", ASSIST, &session, body)).await;
    assert_eq!(status, StatusCode::OK);

    let (app, _) = voice_app(ROOMY, false).await;
    let (_, _, config) = send(&app, get("/api/config")).await;
    assert_eq!(config["print_assistant_voice_enabled"], true);
}

#[tokio::test]
async fn only_a_session_may_speak() {
    let (app, upstream) = voice_app(ROOMY, true).await;
    let (_, key) = user_with_key(&app, "keys@example.com", "read_write").await;
    let (status, _, refused) = say(&app, &key).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(refused["code"], "session_required");
    let (status, _, _) = say(&app, "nonsense").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(upstream.calls(), 0);
}

#[tokio::test]
async fn it_answers_the_words_and_sends_only_the_clip() {
    let (app, upstream) = voice_app(ROOMY, false).await;
    let (session, _) = register(&app, "voice@example.com", PW).await;
    upstream.hears(" two\ntreasures,\u{202e} please. ");
    let (status, headers, answer) = say(&app, &session).await;
    assert_eq!(status, StatusCode::OK, "{answer:?}");
    assert_eq!(answer, json!({ "text": "two treasures, please." }));
    assert_eq!(cache_control(&headers), Some("no-store"));

    assert_eq!(upstream.seen.lock().unwrap()[0].0, "test-voice-key");
    let fields = upstream.fields();
    let value = |name: &str| {
        let found = fields.iter().find(|(field, _)| field == name);
        found.map(|(_, value)| value.as_str())
    };
    assert_eq!(value("model_id"), Some("test-stt"));
    assert_eq!(value("file"), Some("opus"));
    assert_eq!(value("file_format"), Some("other"));
    assert_eq!(value("diarize"), Some("false"));
    assert_eq!(value("tag_audio_events"), Some("false"));
    // No game, so nothing to listen for (key terms cost extra).
    assert_eq!(value("keyterms"), None);

    // Raw PCM is named as what it is.
    let pcm = clip(TRANSCRIBE, &session, "audio/pcm", vec![0; 6_400]);
    assert_eq!(send(&app, pcm).await.0, StatusCode::OK);
    let format =
        |(name, value): &(String, String)| name == "file_format" && value == "pcm_s16le_16";
    assert!(upstream.fields().iter().any(format));
}

#[tokio::test]
async fn a_bad_body_is_refused_before_it_is_paid_for() {
    let one = DailyLimits {
        per_user: 1,
        total: 1,
    };
    let (app, upstream) = voice_app(one, false).await;
    let (session, _) = register(&app, "bodies@example.com", PW).await;
    for (content_type, bytes, expected) in [
        ("application/json", 4, StatusCode::UNSUPPORTED_MEDIA_TYPE),
        ("audio/mpeg", 4, StatusCode::UNSUPPORTED_MEDIA_TYPE),
        (
            "audio/pcm; rate=8000",
            6_400,
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
        ),
        ("audio/webm", 0, StatusCode::UNPROCESSABLE_ENTITY),
        ("audio/pcm", 6_401, StatusCode::UNPROCESSABLE_ENTITY),
        (
            "audio/webm",
            MAX_COMPRESSED_BYTES + 1,
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            "audio/webm",
            MAX_AUDIO_BYTES + 1,
            StatusCode::PAYLOAD_TOO_LARGE,
        ),
    ] {
        let request = clip(TRANSCRIBE, &session, content_type, vec![0; bytes]);
        let (status, _, refused) = send(&app, request).await;
        assert_eq!(status, expected, "{content_type} {bytes} {refused:?}");
        assert!(refused["error"].is_string(), "{refused:?}");
    }
    assert_eq!(upstream.calls(), 0);
    let largest = clip(TRANSCRIBE, &session, "audio/wav", vec![0; MAX_AUDIO_BYTES]);
    assert_eq!(send(&app, largest).await.0, StatusCode::OK);
}

#[tokio::test]
async fn voice_has_its_own_daily_caps() {
    let limits = DailyLimits {
        per_user: 1,
        total: 2,
    };
    let (app, upstream) = voice_app(limits, false).await;
    let (ann, _) = register(&app, "ann@example.com", PW).await;
    let (ben, _) = register(&app, "ben@example.com", PW).await;
    let (cat, _) = register(&app, "cat@example.com", PW).await;
    assert_eq!(say(&app, &ann).await.0, StatusCode::OK);
    let (status, headers, refused) = say(&app, &ann).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert!(headers.contains_key("retry-after"));
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("voice requests")
    );
    assert_eq!(say(&app, &ben).await.0, StatusCode::OK);
    assert_eq!(say(&app, &cat).await.0, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(upstream.calls(), 2);
}

#[tokio::test]
async fn a_game_gives_words_to_listen_for_and_must_be_the_callers() {
    let (app, upstream) = voice_app(ROOMY, false).await;
    let (ann, _) = register(&app, "ann@example.com", PW).await;
    let (mal, _) = register(&app, "mal@example.com", PW).await;
    let deck_id = treasure_deck(&app, &ann, "Prosper").await;
    let game = game_with_deck(&app, &ann, deck_id).await;
    let uri = format!("{TRANSCRIBE}?life_session_id={game}");
    let speak = |bearer: &str| clip(&uri, bearer, "audio/webm", b"opus".to_vec());

    assert_eq!(send(&app, speak(&mal)).await.0, StatusCode::NOT_FOUND);
    assert_eq!(upstream.calls(), 0);

    assert_eq!(send(&app, speak(&ann)).await.0, StatusCode::OK);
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
    let (_, _, me) = send(&app, get_with_bearer("/api/auth/me", &ann)).await;
    let user_id = i32::try_from(me["user"]["id"].as_i64().unwrap()).unwrap();
    let analytics = || charge_user_class(&app.state, StricterClass::Analytics, user_id);
    let mut without = false;
    // One read is earned back every two seconds, which a stalled run may straddle.
    for _ in 0..3 {
        while analytics().await.is_ok() {}
        assert_eq!(send(&app, speak(&ann)).await.0, StatusCode::OK);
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
    let (app, upstream) = voice_app(ROOMY, false).await;
    let (session, _) = register(&app, "down@example.com", PW).await;
    let secret = r#"{"detail":"upstream says: quota of key test-voice-key"}"#;
    // Spread over accounts: each has five clips a minute.
    let (second, _) = register(&app, "down2@example.com", PW).await;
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
        let speaker = if index < 4 { &session } else { &second };
        let (got, _, refused) = say(&app, speaker).await;
        assert_eq!(got, expected, "{status} {body}");
        assert!(
            !refused.to_string().contains("upstream says"),
            "{refused:?}"
        );
    }
    assert_eq!(upstream.calls(), 8);
    assert_eq!(*upstream.redirected.lock().unwrap(), 0);
}
