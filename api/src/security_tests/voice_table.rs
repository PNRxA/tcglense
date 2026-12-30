//! The spoken print's test table: the real router with a scripted model and a local stand-in for
//! ElevenLabs, the players at it, and what they do there. Shared by `super::life_device_voice`
//! (the device's routes), `super::print_assistant` (what is worked out, and for whom) and
//! `super::print_assistant_voice` (speech to text).

use std::sync::{Arc, Mutex};

use axum::{
    extract::State,
    routing::{any, post},
};
use sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, sea_query::Expr};

use super::harness::*;
use super::life_devices::{PW, paired_device};
use super::printers::paired_printer;
use crate::{
    config::Config,
    entities::{
        card, life_device_proposal,
        prelude::{LifeDeviceProposal, PrintJob},
        print_job,
    },
    print_assistant::{
        PrintAssistant,
        scripted::{Script, Step, uses},
        settings::{DailyLimits, PrintAssistantConfig, VoiceConfig},
        voice::SpeechToText,
    },
};

pub(super) const DEVICE: &str = "/api/life-devices/device";
/// A fifth of a second of raw PCM.
pub(super) const CLIP: usize = 6_400;

pub(super) const ROOMY: DailyLimits = DailyLimits {
    per_user: 1_000,
    total: 1_000,
};

pub(super) struct Table {
    pub app: TestApp,
    pub script: Arc<Script>,
    pub upstream: Upstream,
}

/// A table with the seeded catalog, whose model answers from `steps`. `limits` are the
/// assistant's and the voice's, counted apart.
pub(super) async fn table_with(steps: Vec<Step>, limits: DailyLimits, mcp: bool) -> Table {
    table_with_limits(steps, limits, limits, mcp).await
}

/// [`table_with`], with the assistant's limits and the voice's set apart.
pub(super) async fn table_with_limits(
    steps: Vec<Step>,
    limits: DailyLimits,
    voice_limits: DailyLimits,
    mcp: bool,
) -> Table {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let upstream = Upstream::start().await;
    let base = test_state().await;
    crate::catalog::seed_all(&base.db).await;
    let settings = PrintAssistantConfig {
        api_key: "test-key".to_string(),
        model: "test-model".to_string(),
        limits,
        voice: VoiceConfig {
            api_key: "test-voice-key".to_string(),
            model: "test-stt".to_string(),
            limits: voice_limits,
        },
    };
    let config = Config {
        printers_enabled: true,
        life_devices_enabled: true,
        mcp_enabled: mcp,
        trust_proxy_headers: true,
        print_assistant: Some(settings.clone()),
        ..(*base.config).clone()
    };
    let http = reqwest::Client::new();
    let mut state = crate::state::AppState::new(config, base.db, http.clone(), http, None)
        .expect("state with a real client");
    let script = Script::new(steps);
    let speech = SpeechToText::new(
        &settings.voice,
        state.notify_http.clone(),
        upstream.url.clone(),
    );
    let assistant = PrintAssistant::with_parts(settings, script.clone(), speech);
    state.print_assistant = Some(Arc::new(assistant));
    Table {
        app: test_app_over(state),
        script,
        upstream,
    }
}

pub(super) async fn table() -> Table {
    table_with(Vec::new(), ROOMY, false).await
}

/// Who is sitting at the table: an account, its life counter, its game.
pub(super) struct Player {
    pub session: String,
    pub token: String,
    pub game: i64,
}

impl Table {
    pub async fn post(
        &self,
        path: &str,
        bearer: &str,
        body: Value,
    ) -> (StatusCode, HeaderMap, Value) {
        let request = json_with_bearer("POST", &format!("{DEVICE}{path}"), bearer, body);
        send(&self.app, request).await
    }

    pub async fn player(&self, email: &str, ip: &str) -> Player {
        let (session, _) = register(&self.app, email, PW).await;
        self.seated(session, ip).await
    }

    /// `session`'s own counter, and a game it started.
    pub async fn seated(&self, session: String, ip: &str) -> Player {
        let (_, token) = paired_device(&self.app, &session, ip).await;
        let body = json!({ "player_count": 2 });
        let (status, _, created) = self.post("/games", &token, body).await;
        assert_eq!(status, StatusCode::CREATED, "{created:?}");
        Player {
            session,
            token,
            game: created["game"]["id"].as_i64().unwrap(),
        }
    }

    pub async fn say(&self, token: &str, game: i64) -> (StatusCode, HeaderMap, Value) {
        let uri = format!("{DEVICE}/games/{game}/voice/transcribe");
        send(&self.app, clip(&uri, token, "audio/pcm", vec![0; CLIP])).await
    }

    pub async fn ask(&self, token: &str, game: i64) -> (StatusCode, HeaderMap, Value) {
        self.ask_for(token, game, "print the monarch").await
    }

    pub async fn ask_for(
        &self,
        token: &str,
        game: i64,
        request: &str,
    ) -> (StatusCode, HeaderMap, Value) {
        let body = json!({ "request": request });
        self.post(&format!("/games/{game}/voice/assist"), token, body)
            .await
    }

    pub async fn print(
        &self,
        token: &str,
        proposal: &str,
        printer: i64,
        copies: i64,
    ) -> (StatusCode, Value) {
        let body = json!({ "printer_id": printer, "copies": copies });
        let path = format!("/voice/proposals/{proposal}/print");
        let (status, _, answer) = self.post(&path, token, body).await;
        (status, answer)
    }

    /// [`Self::player`] with a paired printer: one who may ask.
    pub async fn printing_player(&self, email: &str, ip: &str) -> Player {
        let player = self.player(email, ip).await;
        paired_printer(&self.app, &player.session, ip).await;
        player
    }

    /// Have the monarch proposed to `player`'s device: the proposal's id.
    pub async fn monarch(&self, player: &Player) -> String {
        self.script.push(proposes(json!([{ "helper": "monarch" }])));
        let (status, _, answer) = self.ask(&player.token, player.game).await;
        assert_eq!(status, StatusCode::OK, "{answer:?}");
        answer["proposals"][0]["id"].as_str().unwrap().to_string()
    }

    pub async fn jobs(&self) -> Vec<print_job::Model> {
        PrintJob::find().all(&self.app.state.db).await.unwrap()
    }

    /// Make every remembered proposal `age` old.
    pub async fn age(&self, age: chrono::Duration) {
        LifeDeviceProposal::update_many()
            .col_expr(
                life_device_proposal::Column::CreatedAt,
                Expr::value(chrono::Utc::now() - age),
            )
            .exec(&self.app.state.db)
            .await
            .unwrap();
    }

    pub async fn remembered(&self) -> u64 {
        let db = &self.app.state.db;
        LifeDeviceProposal::find().count(db).await.unwrap()
    }
}

pub(super) fn proposes(prints: Value) -> Step {
    uses(&[(
        "propose_prints",
        json!({ "message": "Here you go.", "prints": prints }),
    )])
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

/// A deck of `session`'s holding one card that makes a Treasure: its id.
pub(super) async fn treasure_deck(app: &TestApp, session: &str, name: &str) -> i64 {
    let maker = card::Entity::find()
        .filter(card::Column::Game.eq("mtg"))
        .one(&app.state.db)
        .await
        .unwrap()
        .expect("a seeded card");
    card::Entity::update_many()
        .col_expr(
            card::Column::TokenParts,
            Expr::value(
                json!([{ "id": "gone", "name": "Treasure", "type_line": "Token Artifact — Treasure" }])
                    .to_string(),
            ),
        )
        .filter(card::Column::Id.eq(maker.id))
        .exec(&app.state.db)
        .await
        .unwrap();
    let (status, _, deck) = send(
        app,
        json_with_bearer("POST", "/api/decks/mtg", session, json!({ "name": name })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{deck:?}");
    let deck_id = deck["id"].as_i64().unwrap();
    let (status, _, body) = send(
        app,
        json_with_bearer(
            "PUT",
            &format!("/api/decks/mtg/{deck_id}/cards/{}", maker.external_id),
            session,
            json!({
                "quantity": 1,
                "foil_quantity": 0,
                "section_id": deck["sections"][1]["id"],
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    deck_id
}

/// A game of `session`'s with `deck_id` at the first seat: its id.
pub(super) async fn game_with_deck(app: &TestApp, session: &str, deck_id: i64) -> i64 {
    let (status, _, game) = send(
        app,
        json_with_bearer(
            "POST",
            "/api/tools/mtg/life/sessions",
            session,
            json!({ "players": [{ "name": "Alice", "deck_id": deck_id }, { "name": "Bob" }] }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{game:?}");
    game["session"]["id"].as_i64().unwrap()
}

/// ElevenLabs' stand-in: answers `status` + `answer`, keeps what it was sent.
#[derive(Clone)]
pub(super) struct Upstream {
    pub url: String,
    answer: Arc<Mutex<(StatusCode, String)>>,
    /// Each request's key header and body (lossily, as text).
    pub seen: Arc<Mutex<Vec<(String, String)>>>,
    /// Requests to where every answer's `Location` points.
    pub redirected: Arc<Mutex<usize>>,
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
