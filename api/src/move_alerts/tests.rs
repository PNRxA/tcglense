//! The big-move engine against a real (in-memory SQLite) database: what fires, what doesn't,
//! the cooldown, the latch-on-delivery ledger, and the incremental-pass cursor. Delivery is
//! observed through the capturing emailer (the email channel needs no network); a failing
//! channel is a stored Discord URL the sender's re-validation refuses before any request.

use chrono::{DateTime, Utc};
use sea_orm::{ActiveModelTrait, EntityTrait, PaginatorTrait, Set};

use super::*;
use crate::email::{Emailer, Mailbox};
use crate::entities::prelude::PriceMoveNotification;
use crate::entities::{card_price_history, price_move_notification};
use crate::test_support::{insert_card, insert_holding, insert_user, migrated_memory_db};

const GAME: &str = crate::scryfall::GAME;

fn at(stamp: &str) -> DateTime<Utc> {
    stamp.parse().unwrap()
}

/// A subscriber row: big moves on with the given settings, the email channel on (delivered by
/// the capturing emailer). `updated_at` is pinned so the narrowing can be exercised.
async fn subscriber(
    db: &DatabaseConnection,
    email: &str,
    enabled: bool,
    percent: i32,
    window_days: i32,
    direction: &str,
    updated_at: DateTime<Utc>,
) -> i32 {
    let user_id = insert_user(db, email).await;
    alert_channel::ActiveModel {
        user_id: Set(user_id),
        email_enabled: Set(true),
        collection_move_enabled: Set(enabled),
        collection_move_percent: Set(percent),
        collection_move_window_days: Set(window_days),
        collection_move_min_price: Set("1.00".to_string()),
        collection_move_direction: Set(direction.to_string()),
        created_at: Set(updated_at),
        updated_at: Set(updated_at),
        ..Default::default()
    }
    .insert(db)
    .await
    .unwrap();
    user_id
}

async fn price(
    db: &DatabaseConnection,
    card_id: i32,
    date: &str,
    usd: Option<&str>,
    foil: Option<&str>,
) {
    card_price_history::ActiveModel {
        game: Set(GAME.to_string()),
        card_id: Set(card_id),
        as_of_date: Set(date.to_string()),
        price_usd: Set(usd.map(str::to_string)),
        price_usd_foil: Set(foil.map(str::to_string)),
        created_at: Set(Utc::now()),
        ..Default::default()
    }
    .insert(db)
    .await
    .unwrap();
}

struct Harness {
    db: DatabaseConnection,
    mailbox: Mailbox,
    emailer: Emailer,
    http: reqwest::Client,
    state: PassState,
}

impl Harness {
    async fn new() -> Self {
        let mailbox = Mailbox::default();
        Self {
            db: migrated_memory_db().await,
            emailer: Emailer::Capture(mailbox.clone()),
            mailbox,
            http: reqwest::Client::new(),
            state: PassState::default(),
        }
    }

    async fn pass(&mut self, now: &str) -> bool {
        let delivering = Delivering {
            notify_http: &self.http,
            emailer: &self.emailer,
            email_globally_enabled: true,
            public_site_url: "https://x.test",
        };
        evaluate_all(&self.db, &delivering, &mut self.state, at(now)).await
    }

    fn sent_to(&self, email: &str) -> Vec<crate::email::OutgoingEmail> {
        self.mailbox
            .emails()
            .into_iter()
            .filter(|sent| sent.to == email)
            .collect()
    }

    async fn ledger(&self) -> Vec<price_move_notification::Model> {
        PriceMoveNotification::find().all(&self.db).await.unwrap()
    }
}

/// Fires once for a held card that moved, never for an unowned card or an unheld finish; not
/// again inside the window (even as it keeps climbing); again once the cooldown has passed.
#[tokio::test]
async fn fires_once_then_cools_down_for_the_window() {
    let mut h = Harness::new().await;
    let early = at("2025-12-01T00:00:00Z");
    let user = subscriber(&h.db, "owner@example.com", true, 25, 7, "up", early).await;

    let held = insert_card(&h.db, "held").await;
    let unowned = insert_card(&h.db, "unowned").await;
    let foil_only = insert_card(&h.db, "foil-only").await;
    insert_holding(&h.db, user, held, 1, 0).await;
    insert_holding(&h.db, user, foil_only, 0, 2).await;

    // Baseline 2026-01-01 → latest 2026-01-08.
    price(&h.db, held, "2026-01-01", Some("1.00"), None).await;
    price(&h.db, held, "2026-01-08", Some("1.50"), None).await;
    price(&h.db, unowned, "2026-01-01", Some("1.00"), None).await;
    price(&h.db, unowned, "2026-01-08", Some("9.00"), None).await;
    // The held foil is flat; only the unheld regular finish moved.
    price(&h.db, foil_only, "2026-01-01", Some("1.00"), Some("5.00")).await;
    price(&h.db, foil_only, "2026-01-08", Some("9.00"), Some("5.00")).await;

    assert!(h.pass("2026-01-08T12:00:00Z").await);
    let sent = h.sent_to("owner@example.com");
    assert_eq!(sent.len(), 1, "one digest");
    assert_eq!(sent[0].subject, "Card held rose 50% (7 days)");
    assert!(
        sent[0].text.contains("$1.00 → $1.50 (+50%)"),
        "{}",
        sent[0].text
    );
    assert!(sent[0].text.contains("https://x.test/cards/mtg/cards/held"));
    let ledger = h.ledger().await;
    assert_eq!(ledger.len(), 1);
    assert_eq!(
        (
            ledger[0].card_id,
            ledger[0].finish.as_str(),
            ledger[0].direction.as_str()
        ),
        (held, "nonfoil", "up")
    );
    assert_eq!(ledger[0].as_of_date, "2026-01-08");
    assert_eq!(
        (ledger[0].baseline_price.as_str(), ledger[0].price.as_str()),
        ("1.00", "1.50")
    );

    // A re-run (even a full one, from a fresh cursor) doesn't re-send.
    h.state = PassState::default();
    assert!(h.pass("2026-01-08T13:00:00Z").await);
    assert_eq!(h.sent_to("owner@example.com").len(), 1);

    // Three days on it has doubled from its baseline — but it fired inside this window.
    price(&h.db, held, "2026-01-11", Some("2.00"), None).await;
    assert!(h.pass("2026-01-11T12:00:00Z").await);
    assert_eq!(h.sent_to("owner@example.com").len(), 1, "cooling down");

    // A window after it fired: $1.50 (2026-01-08) → $2.00 is +33%, and the cooldown is over.
    price(&h.db, held, "2026-01-15", Some("2.00"), None).await;
    assert!(h.pass("2026-01-15T12:00:00Z").await);
    let sent = h.sent_to("owner@example.com");
    assert_eq!(sent.len(), 2, "fires again after the cooldown");
    assert!(
        sent[1].text.contains("$1.50 → $2.00 (+33%)"),
        "{}",
        sent[1].text
    );
    let ledger = h.ledger().await;
    assert_eq!(ledger.len(), 1, "the row moves forward, never duplicates");
    assert_eq!(ledger[0].as_of_date, "2026-01-15");
}

/// A disabled subscription, the wrong direction and a sub-threshold move send nothing; several
/// movers arrive as one digest naming each, and every one is latched.
#[tokio::test]
async fn settings_gate_and_several_movers_are_one_digest() {
    let mut h = Harness::new().await;
    let early = at("2025-12-01T00:00:00Z");
    let off = subscriber(&h.db, "off@example.com", false, 25, 7, "up", early).await;
    let down = subscriber(&h.db, "down@example.com", true, 25, 7, "down", early).await;
    let high = subscriber(&h.db, "high@example.com", true, 300, 7, "both", early).await;
    let all = subscriber(&h.db, "all@example.com", true, 25, 7, "both", early).await;

    let a = insert_card(&h.db, "a").await;
    let b = insert_card(&h.db, "b").await;
    for user in [off, down, high, all] {
        insert_holding(&h.db, user, a, 1, 0).await;
        insert_holding(&h.db, user, b, 0, 1).await;
    }
    price(&h.db, a, "2026-01-01", Some("2.00"), None).await;
    price(&h.db, a, "2026-01-08", Some("3.00"), None).await; // +50%
    price(&h.db, b, "2026-01-01", None, Some("10.00")).await;
    price(&h.db, b, "2026-01-08", None, Some("4.00")).await; // foil -60%

    assert!(h.pass("2026-01-08T12:00:00Z").await);
    assert!(h.sent_to("off@example.com").is_empty(), "not subscribed");
    assert!(h.sent_to("high@example.com").is_empty(), "under their 300%");
    let down_sent = h.sent_to("down@example.com");
    assert_eq!(down_sent.len(), 1);
    assert!(
        down_sent[0]
            .text
            .contains("Card b (TST #1, foil) $10.00 → $4.00 (-60%)")
    );
    assert!(
        !down_sent[0].text.contains("$2.00 → $3.00"),
        "a rise isn't news to 'down'"
    );

    let all_sent = h.sent_to("all@example.com");
    assert_eq!(all_sent.len(), 1, "one digest, not one message per card");
    assert_eq!(all_sent[0].subject, "2 cards you own moved 25%+ (7 days)");
    let text = &all_sent[0].text;
    let (foil, regular) = (text.find("-60%").unwrap(), text.find("+50%").unwrap());
    assert!(foil < regular, "biggest move first: {text}");
    assert!(text.contains("https://x.test/collection/mtg"));

    let ledger = h.ledger().await;
    let rows_for = |user: i32| ledger.iter().filter(|row| row.user_id == user).count();
    assert_eq!(rows_for(all), 2);
    assert_eq!(rows_for(down), 1);
    assert_eq!(rows_for(off) + rows_for(high), 0);
}

/// Nothing is latched without a delivery: no channel at all is not a failure, a failing channel
/// puts that user in the retry set (the pass still completes), and the next — narrowed — pass
/// retries them even though their settings didn't change, delivering and latching once a
/// channel works.
#[tokio::test]
async fn the_ledger_is_written_only_on_delivery() {
    let mut h = Harness::new().await;
    let early = at("2025-12-01T00:00:00Z");
    let card = insert_card(&h.db, "c").await;
    price(&h.db, card, "2026-01-01", Some("1.00"), None).await;
    price(&h.db, card, "2026-01-08", Some("2.00"), None).await;

    // Subscribed, holding the card, but with no channel on.
    let quiet = insert_user(&h.db, "quiet@example.com").await;
    alert_channel::ActiveModel {
        user_id: Set(quiet),
        discord_enabled: Set(false),
        telegram_enabled: Set(false),
        email_enabled: Set(false),
        collection_move_enabled: Set(true),
        created_at: Set(early),
        updated_at: Set(early),
        ..Default::default()
    }
    .insert(&h.db)
    .await
    .unwrap();
    insert_holding(&h.db, quiet, card, 1, 0).await;

    assert!(
        h.pass("2026-01-08T12:00:00Z").await,
        "no channel is not a failure"
    );
    assert!(h.ledger().await.is_empty());

    // A Discord URL the sender refuses (a stored row the save would have rejected): a usable
    // channel that fails. The settings change bumps `updated_at`, so the narrowed pass sees it.
    let row = AlertChannel::find()
        .filter(alert_channel::Column::UserId.eq(quiet))
        .one(&h.db)
        .await
        .unwrap()
        .unwrap();
    let mut active: alert_channel::ActiveModel = row.into();
    active.discord_enabled = Set(true);
    active.discord_webhook_url = Set(Some("https://evil.example/api/webhooks/1/x".to_string()));
    active.updated_at = Set(at("2026-01-08T12:30:00Z"));
    let row = active.update(&h.db).await.unwrap();
    assert!(
        h.pass("2026-01-08T13:00:00Z").await,
        "a failed delivery doesn't hold the pass back"
    );
    assert!(h.ledger().await.is_empty());
    assert!(h.state.games[GAME].retry.contains(&quiet));

    // Email on, through a write that leaves `updated_at` before the last pass: only the retry
    // set reaches them — the re-run delivers and latches, and the set empties.
    let mut active: alert_channel::ActiveModel = row.into();
    active.email_enabled = Set(true);
    active.update(&h.db).await.unwrap();
    assert!(h.pass("2026-01-08T14:00:00Z").await);
    assert_eq!(h.sent_to("quiet@example.com").len(), 1);
    assert_eq!(h.ledger().await.len(), 1);
    assert!(h.state.games[GAME].retry.is_empty());
}

/// A subscriber whose channel keeps failing is retried alone: the passes stay narrowed (a
/// subscriber outside the retry set and unchanged since isn't re-read), and `since` advances.
#[tokio::test]
async fn a_failing_channel_is_retried_alone_and_never_forces_a_full_pass() {
    let mut h = Harness::new().await;
    let early = at("2025-12-01T00:00:00Z");
    let card = insert_card(&h.db, "f").await;
    price(&h.db, card, "2026-01-01", Some("1.00"), None).await;
    price(&h.db, card, "2026-01-08", Some("2.00"), None).await;
    let broken = broken_subscriber(&h.db, "broken@example.com", early).await;
    insert_holding(&h.db, broken, card, 1, 0).await;

    assert!(h.pass("2026-01-08T12:00:00Z").await);
    assert_eq!(h.state.since, Some(at("2026-01-08T12:00:00Z")));
    assert!(h.state.games[GAME].retry.contains(&broken));

    // Subscribed before that pass and never evaluated by it (a direct write): a full pass would
    // reach them, a narrowed one doesn't.
    let unchanged = subscriber(&h.db, "unchanged@example.com", true, 25, 7, "up", early).await;
    insert_holding(&h.db, unchanged, card, 1, 0).await;
    assert!(h.pass("2026-01-08T13:00:00Z").await);
    assert!(
        h.sent_to("unchanged@example.com").is_empty(),
        "still narrowed despite the failure"
    );
    assert_eq!(h.state.since, Some(at("2026-01-08T13:00:00Z")));
    assert!(h.state.games[GAME].retry.contains(&broken), "retried again");
}

/// More failing users than the retry set holds: the set is dropped and the game's next pass is
/// one full pass.
#[tokio::test]
async fn an_overflowing_retry_set_falls_back_to_one_full_pass() {
    let mut h = Harness::new().await;
    let early = at("2025-12-01T00:00:00Z");
    let card = insert_card(&h.db, "o").await;
    price(&h.db, card, "2026-01-01", Some("1.00"), None).await;
    price(&h.db, card, "2026-01-08", Some("2.00"), None).await;
    for n in 0..=MAX_RETRY_USERS {
        let user = broken_subscriber(&h.db, &format!("broken{n}@example.com"), early).await;
        insert_holding(&h.db, user, card, 1, 0).await;
    }

    assert!(h.pass("2026-01-08T12:00:00Z").await);
    assert!(h.state.games[GAME].retry.is_empty());
    assert_eq!(h.state.games[GAME].completed, None);

    let unchanged = subscriber(&h.db, "unchanged@example.com", true, 25, 7, "up", early).await;
    insert_holding(&h.db, unchanged, card, 1, 0).await;
    assert!(h.pass("2026-01-08T13:00:00Z").await);
    assert_eq!(
        h.sent_to("unchanged@example.com").len(),
        1,
        "the full pass reaches everyone"
    );
}

/// The sync tick stamps today complete before the provider refresh (yesterday's prices) and
/// re-captures today afterwards: a pass in that gap sees no move, and the re-stamp — same date,
/// new `finished_at` — is a full pass against the fresh slice. Re-stamping again re-evaluates
/// but never re-sends (the cooldown covers the same capture date).
#[tokio::test]
async fn a_same_day_recapture_is_a_full_pass_and_never_double_notifies() {
    let mut h = Harness::new().await;
    let early = at("2025-12-01T00:00:00Z");
    let user = subscriber(&h.db, "recap@example.com", true, 25, 1, "up", early).await;
    let card = insert_card(&h.db, "r").await;
    insert_holding(&h.db, user, card, 1, 0).await;
    price(&h.db, card, "2026-01-07", Some("1.00"), None).await;
    // The pre-refresh capture: today's row holds yesterday's price.
    price(&h.db, card, "2026-01-08", Some("1.00"), None).await;
    stamp(&h.db, "2026-01-08", "2026-01-08T00:05:00Z").await;

    assert!(h.pass("2026-01-08T00:30:00Z").await);
    assert!(
        h.sent_to("recap@example.com").is_empty(),
        "nothing moved yet"
    );
    assert!(h.pass("2026-01-08T00:45:00Z").await);

    // The refresh lands and the re-capture rewrites today's row, re-stamping the same date.
    set_price(&h.db, card, "2026-01-08", "1.60").await;
    stamp(&h.db, "2026-01-08", "2026-01-08T02:00:00Z").await;
    assert!(h.pass("2026-01-08T03:00:00Z").await);
    let sent = h.sent_to("recap@example.com");
    assert_eq!(sent.len(), 1, "the fresh slice was evaluated");
    assert!(
        sent[0].text.contains("$1.00 → $1.60 (+60%)"),
        "{}",
        sent[0].text
    );

    // Another re-stamp of the same day: a full pass, but the card is cooling.
    stamp(&h.db, "2026-01-08", "2026-01-08T04:00:00Z").await;
    assert!(h.pass("2026-01-08T05:00:00Z").await);
    h.state = PassState::default();
    assert!(h.pass("2026-01-08T06:00:00Z").await);
    assert_eq!(h.sent_to("recap@example.com").len(), 1, "never twice");
    assert_eq!(h.ledger().await.len(), 1);
}

/// Between two captures a pass evaluates only subscribers whose settings changed since the last
/// completed pass; a new capture date evaluates everyone again.
#[tokio::test]
async fn a_pass_between_captures_only_sees_changed_settings() {
    let mut h = Harness::new().await;
    let card = insert_card(&h.db, "n").await;
    price(&h.db, card, "2026-01-01", Some("1.00"), None).await;
    price(&h.db, card, "2026-01-08", Some("2.00"), None).await;

    // Nobody subscribed yet: a full pass that completes.
    assert!(h.pass("2026-01-08T12:00:00Z").await);

    // A subscriber whose row predates that pass (a direct write that didn't bump
    // `updated_at`): the narrowed pass doesn't look at them …
    let stale = subscriber(
        &h.db,
        "stale@example.com",
        true,
        25,
        7,
        "up",
        at("2026-01-01T00:00:00Z"),
    )
    .await;
    insert_holding(&h.db, stale, card, 1, 0).await;
    assert!(h.pass("2026-01-08T13:00:00Z").await);
    assert!(h.sent_to("stale@example.com").is_empty(), "narrowed out");

    // … a subscriber who saved settings after it is evaluated …
    let fresh = subscriber(
        &h.db,
        "fresh@example.com",
        true,
        25,
        7,
        "up",
        at("2026-01-08T13:30:00Z"),
    )
    .await;
    insert_holding(&h.db, fresh, card, 1, 0).await;
    assert!(h.pass("2026-01-08T14:00:00Z").await);
    assert_eq!(h.sent_to("fresh@example.com").len(), 1);

    // … and the next capture date is a full pass again.
    price(&h.db, card, "2026-01-09", Some("2.10"), None).await;
    assert!(h.pass("2026-01-09T12:00:00Z").await);
    assert_eq!(
        h.sent_to("stale@example.com").len(),
        1,
        "the full pass reaches everyone"
    );
    assert_eq!(
        h.sent_to("fresh@example.com").len(),
        1,
        "still cooling down"
    );
}

/// Ledger rows measured long before the latest capture are pruned each pass; recent ones stay.
#[tokio::test]
async fn old_ledger_rows_are_pruned() {
    let mut h = Harness::new().await;
    let card = insert_card(&h.db, "p").await;
    price(&h.db, card, "2026-01-08", Some("1.00"), None).await;
    let user = insert_user(&h.db, "prune@example.com").await;
    for (card_id, as_of) in [(1, "2025-10-01"), (2, "2026-01-01")] {
        price_move_notification::ActiveModel {
            user_id: Set(user),
            game: Set(GAME.to_string()),
            card_id: Set(card_id),
            finish: Set("nonfoil".to_string()),
            direction: Set("up".to_string()),
            as_of_date: Set(as_of.to_string()),
            baseline_price: Set("1.00".to_string()),
            price: Set("2.00".to_string()),
            notified_at: Set(Utc::now()),
            ..Default::default()
        }
        .insert(&h.db)
        .await
        .unwrap();
    }
    assert!(h.pass("2026-01-08T12:00:00Z").await);
    assert_eq!(PriceMoveNotification::find().count(&h.db).await.unwrap(), 1);
    assert_eq!(h.ledger().await[0].card_id, 2);
}

/// The prune is relative to the capture date, never the clock: with captures stalled for
/// months, the row the cooldown reads survives and a full pass doesn't re-send.
#[tokio::test]
async fn a_stalled_capture_never_prunes_what_its_cooldown_reads() {
    let mut h = Harness::new().await;
    let early = at("2025-12-01T00:00:00Z");
    let user = subscriber(&h.db, "stall@example.com", true, 25, 7, "up", early).await;
    let card = insert_card(&h.db, "s").await;
    insert_holding(&h.db, user, card, 1, 0).await;
    price(&h.db, card, "2026-01-01", Some("1.00"), None).await;
    price(&h.db, card, "2026-01-08", Some("2.00"), None).await;

    assert!(h.pass("2026-01-08T12:00:00Z").await);
    assert_eq!(h.sent_to("stall@example.com").len(), 1);
    // Half a year later, nothing captured since; a fresh cursor = a full pass.
    for now in ["2026-07-01T12:00:00Z", "2026-07-02T12:00:00Z"] {
        h.state = PassState::default();
        assert!(h.pass(now).await);
    }
    assert_eq!(h.ledger().await.len(), 1, "kept");
    assert_eq!(h.sent_to("stall@example.com").len(), 1, "not re-sent");
}

/// A subscriber whose only usable channel is a stored Discord URL the sender refuses.
async fn broken_subscriber(db: &DatabaseConnection, email: &str, updated_at: DateTime<Utc>) -> i32 {
    let user_id = insert_user(db, email).await;
    alert_channel::ActiveModel {
        user_id: Set(user_id),
        discord_enabled: Set(true),
        discord_webhook_url: Set(Some("https://evil.example/api/webhooks/1/x".to_string())),
        email_enabled: Set(false),
        collection_move_enabled: Set(true),
        created_at: Set(updated_at),
        updated_at: Set(updated_at),
        ..Default::default()
    }
    .insert(db)
    .await
    .unwrap();
    user_id
}

/// Stamp `date`'s card capture complete, written at `finished_at`.
async fn stamp(db: &DatabaseConnection, date: &str, finished_at: &str) {
    crate::catalog::ingest_state::put(
        db,
        crate::catalog::ingest_state::StateFields {
            game: GAME,
            dataset: crate::catalog::capture_state::CARD_CAPTURE,
            status: "complete",
            source_updated_at: Some(date),
            detail: "test",
            sets_imported: 0,
            cards_imported: 0,
            started_at: at(finished_at),
            finished_at: Some(at(finished_at)),
        },
    )
    .await
    .unwrap();
}

/// Rewrite a stored history row's regular price (the post-refresh re-capture).
async fn set_price(db: &DatabaseConnection, card_id: i32, date: &str, usd: &str) {
    let row = crate::entities::prelude::CardPriceHistory::find()
        .filter(card_price_history::Column::CardId.eq(card_id))
        .filter(card_price_history::Column::AsOfDate.eq(date))
        .one(db)
        .await
        .unwrap()
        .unwrap();
    let mut active: card_price_history::ActiveModel = row.into();
    active.price_usd = Set(Some(usd.to_string()));
    active.update(db).await.unwrap();
}
