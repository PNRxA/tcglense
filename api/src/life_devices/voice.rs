//! A spoken print from a life counter: a clip into words, the words into prints to confirm, and
//! one of those onto a printer. The first two are the print assistant's cores
//! ([`crate::print_assistant`]), run for the device's owner about the game on its screen: its
//! bounds — spend caps, one request at a time — are the account's, whichever of its counters
//! asks. The third is the only way a device token reaches a printer, and only for what
//! [`super::proposals`] remembers offering it.
//!
//! An account with no printer is told so (`409 no_printer`) before anything is spent. The words
//! and the clip are neither stored nor logged.

use bytes::Bytes;
use chrono::Utc;
use sea_orm::EntityTrait;

use super::{
    DEVICE_GAME,
    proposals::{self, Found, PrintOnce, Subject},
};
use crate::{
    devices::{DeviceKind, extractor::unauthorized, store},
    entities::{paired_device, prelude::User, user},
    error::AppError,
    handlers::{printers::dto::SlipRequest, shared::CardResponse, tools::life::load_session},
    print_assistant::{Proposal, assist_for, clean, voice::transcribe_for},
    printers::{
        print::{self, ArtLabel},
        slips::HelperSlip,
    },
    ratelimit::{StricterClass, charge_user_class},
    state::AppState,
};

/// Longest `title` and `detail` a device is sent, in characters: a line or two on its screen.
pub const MAX_LINE_CHARS: usize = 80;

/// One print to confirm on the device.
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceProposal {
    pub id: String,
    pub title: String,
    pub detail: String,
    /// What was asked for; the device may change it.
    pub copies: i32,
}

/// The device's answer to a request: nothing has been printed.
#[derive(Debug)]
pub struct DeviceAnswer {
    pub message: String,
    /// At least one.
    pub printers: Vec<paired_device::Model>,
    pub proposals: Vec<DeviceProposal>,
}

/// What came of a confirmation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Confirmed {
    /// It had been printed before; nothing more was queued.
    pub duplicate: bool,
    pub job_id: i32,
}

/// The owner's printers, the one to offer first in front: online before offline, then the
/// longest paired. `409 no_printer` when there is none.
async fn printers_of(
    state: &AppState,
    user_id: i32,
) -> Result<Vec<paired_device::Model>, AppError> {
    let mut printers = store::list_for_user(&state.db, DeviceKind::Printer, user_id).await?;
    if printers.is_empty() {
        return Err(AppError::CodedConflict {
            code: "no_printer",
            message: "no printer is paired to this account; pair one in the app first".to_string(),
        });
    }
    let now = Utc::now();
    // Stable, over a list that is oldest first.
    printers.sort_by_key(|printer| !store::is_online(printer, now));
    Ok(printers)
}

/// What both paid routes need first, in order: the game (`404`), a printer (`409`), the owner.
async fn ready(
    state: &AppState,
    device: &paired_device::Model,
    game_id: i32,
) -> Result<user::Model, AppError> {
    load_session(state, device.user_id, DEVICE_GAME, game_id).await?;
    printers_of(state, device.user_id).await?;
    User::find_by_id(device.user_id)
        .one(&state.db)
        .await?
        .ok_or_else(|| unauthorized(DeviceKind::LifeCounter))
}

/// The words in `audio` (raw PCM), spoken at `game_id`.
pub async fn transcribe(
    state: &AppState,
    device: &paired_device::Model,
    game_id: i32,
    audio: Bytes,
) -> Result<String, AppError> {
    let owner = ready(state, device, game_id).await?;
    transcribe_for(state, &owner, DEVICE_GAME, game_id, audio).await
}

/// Prints for `request`, made at `game_id`, each remembered for this device.
pub async fn assist(
    state: &AppState,
    device: &paired_device::Model,
    game_id: i32,
    request: &str,
) -> Result<DeviceAnswer, AppError> {
    let owner = ready(state, device, game_id).await?;
    let answer = assist_for(state, &owner, DEVICE_GAME, game_id, request).await?;
    let mut subjects = Vec::with_capacity(answer.proposals.len());
    let mut lines = Vec::with_capacity(answer.proposals.len());
    for proposal in answer.proposals {
        match proposal {
            Proposal::Card { card, copies } => {
                lines.push((line(&card.name), card_detail(&card), copies));
                subjects.push(Subject::Card(card.id));
            }
            Proposal::Slip {
                slip,
                title,
                art,
                copies,
            } => {
                lines.push((line(&title), slip_detail(&slip, art.as_ref()), copies));
                subjects.push(Subject::Slip(*slip));
            }
        }
    }
    let ids = proposals::remember(&state.db, device.id, device.user_id, subjects)
        .await?
        .ok_or_else(|| unauthorized(DeviceKind::LifeCounter))?;
    Ok(DeviceAnswer {
        message: answer.message,
        // Read again: that took a while, and a printer may have come or gone.
        printers: printers_of(state, device.user_id).await?,
        proposals: ids
            .into_iter()
            .zip(lines)
            .map(|(id, (title, detail, copies))| DeviceProposal {
                id,
                title,
                detail,
                copies,
            })
            .collect(),
    })
}

fn expired() -> AppError {
    AppError::CodedNotFound {
        code: "proposal_expired",
        message: "that print has expired; ask for it again".to_string(),
    }
}

/// The one refusal after which the print may exist all the same.
fn unsettled() -> AppError {
    AppError::CodedUnavailable {
        code: "print_unknown",
        message: "that may or may not have printed; check the printer, or try again: it won't \
                  print twice"
            .to_string(),
    }
}

/// Print the proposal `device` was given as `proposal_id`, once. One already printed answers
/// its job before anything else is looked at, so a retry can't be refused (nor charged) for a
/// print that happened. Then `copies`, the owner's Import class — the budget every print route
/// draws on — the printer, the render, and only then the one transaction that queues it.
pub async fn print(
    state: &AppState,
    device: &paired_device::Model,
    proposal_id: &str,
    printer_id: i32,
    copies: i32,
) -> Result<Confirmed, AppError> {
    let already = |job_id| Confirmed {
        duplicate: true,
        job_id,
    };
    let found = proposals::find(&state.db, device.id, proposal_id, Utc::now()).await?;
    let (id, subject) = match found.ok_or_else(expired)? {
        Found::Printed(job_id) => return Ok(already(job_id)),
        Found::Open { id, subject } => (id, subject),
    };
    let copies = print::check_copies(Some(copies))?;
    charge_user_class(state, StricterClass::Import, device.user_id)
        .await
        .map_err(|wait| AppError::BudgetSpent {
            message: "too many prints at once; try again in a moment".to_string(),
            // The limiter's wait is rounded down.
            retry_after_secs: wait.as_secs() + 1,
        })?;
    print::require_printer(state, printer_id, device.user_id).await?;
    let job = match subject {
        Subject::Card(card_id) => print::render_card_for(state, DEVICE_GAME, &card_id)
            .await?
            .job(copies),
        Subject::Slip(slip) => print::render_slip_for(state, &slip.spec()?)
            .await?
            .job(copies),
    };
    match proposals::print_once(&state.db, id, device.user_id, printer_id, job).await? {
        PrintOnce::Enqueued(outcome) => Ok(Confirmed {
            duplicate: false,
            job_id: print::queued(state, printer_id, outcome)?.id,
        }),
        PrintOnce::Already(job_id) => Ok(already(job_id)),
        PrintOnce::Gone => Err(expired()),
        PrintOnce::Unknown => Err(unsettled()),
    }
}

/// `text` as one line that fits the device.
fn line(text: &str) -> String {
    clean(text).chars().take(MAX_LINE_CHARS).collect()
}

/// `head` cut so that `tail` always survives whole after it.
fn line_with_tail(head: &str, tail: &str) -> String {
    let room = MAX_LINE_CHARS.saturating_sub(tail.chars().count() + 1);
    let head: String = clean(head).chars().take(room).collect();
    line(&format!("{} {tail}", head.trim_end()))
}

/// The type line in characters a small screen's font has: the em dash becomes a hyphen.
fn type_line(type_line: &str) -> String {
    type_line.replace('—', "-")
}

fn stats(power: Option<&str>, toughness: Option<&str>) -> String {
    match (power, toughness) {
        (Some(power), Some(toughness)) => format!("{power}/{toughness}"),
        _ => String::new(),
    }
}

/// `Token Creature - Human 1/1 (TMOM 1)`: what tells one "Human" from the next.
fn card_detail(card: &CardResponse) -> String {
    let front = card.faces.first();
    let kind = card
        .type_line
        .as_deref()
        .or_else(|| front.and_then(|face| face.type_line.as_deref()))
        .unwrap_or_default();
    let printing = format!(
        "({} {})",
        card.set_code.to_uppercase(),
        card.collector_number
    );
    let tail = format!(
        "{} {printing}",
        stats(card.power.as_deref(), card.toughness.as_deref())
    );
    line_with_tail(&type_line(kind), tail.trim_start())
}

/// Longest name of the art's card in a custom token's line, in characters: the token's own
/// words keep half of it.
const MAX_ART_NAME_CHARS: usize = 24;

/// A helper's one-line summary; a custom token's own words, since no card says what it is, and
/// whose art it prints: `Token Creature - Beast 3/3: Trample (art: Beast M11 #174)`.
fn slip_detail(slip: &SlipRequest, art: Option<&ArtLabel>) -> String {
    let words = slip_words(slip);
    let Some(art) = art else {
        return words;
    };
    let name: String = clean(&art.card).chars().take(MAX_ART_NAME_CHARS).collect();
    let tail = format!("(art: {} {})", name.trim_end(), art.printing);
    line_with_tail(&words, &tail)
}

fn slip_words(slip: &SlipRequest) -> String {
    let Some(custom) = &slip.custom else {
        let helper = slip.helper.as_deref().and_then(HelperSlip::from_id);
        return line(helper.map_or("", HelperSlip::summary));
    };
    let head = format!(
        "{} {}",
        type_line(custom.type_line.as_deref().unwrap_or_default()),
        stats(custom.power.as_deref(), custom.toughness.as_deref())
    );
    match (clean(&head), custom.text.as_deref().map(clean)) {
        (head, Some(text)) if !text.is_empty() && !head.is_empty() => {
            line(&format!("{head}: {text}"))
        }
        (head, text) if head.is_empty() => line(&text.unwrap_or_default()),
        (head, _) => line(&head),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        entities::card, handlers::printers::dto::CustomSlipRequest, test_support::card_model,
    };

    fn human() -> card::Model {
        card::Model {
            name: "Human".into(),
            set_code: "tmom".into(),
            collector_number: "1".into(),
            type_line: Some("Token Creature — Human".into()),
            power: Some("1".into()),
            toughness: Some("1".into()),
            ..card_model(1)
        }
    }

    #[tokio::test]
    async fn an_unsettled_print_says_so_with_a_code() {
        use axum::response::IntoResponse;
        let response = unsettled().into_response();
        assert_eq!(
            response.status(),
            axum::http::StatusCode::SERVICE_UNAVAILABLE
        );
        let body = axum::body::to_bytes(response.into_body(), 4_096).await;
        let body: serde_json::Value = serde_json::from_slice(&body.unwrap()).unwrap();
        assert_eq!(body["code"], "print_unknown");
        assert_eq!(
            body["error"],
            "that may or may not have printed; check the printer, or try again: it won't print twice"
        );
    }

    #[test]
    fn a_card_is_told_apart_in_one_line() {
        assert_eq!(
            card_detail(&human().into()),
            "Token Creature - Human 1/1 (TMOM 1)"
        );
        let bare = card::Model {
            type_line: None,
            power: None,
            ..human()
        };
        assert_eq!(card_detail(&bare.into()), "(TMOM 1)");
        // However long the type, the printing is still there.
        let long = card::Model {
            type_line: Some("Légendaire ".repeat(20)),
            ..human()
        };
        let detail = card_detail(&long.into());
        assert!(detail.ends_with(" 1/1 (TMOM 1)"), "{detail}");
        assert!(detail.chars().count() <= MAX_LINE_CHARS);
    }

    #[test]
    fn a_slip_says_what_it_is_in_one_line() {
        let drawn = |art: Option<ArtLabel>,
                     type_line: Option<&str>,
                     text: Option<&str>,
                     size: Option<&str>| {
            let slip = SlipRequest {
                helper: None,
                custom: Some(CustomSlipRequest {
                    name: "Beast".into(),
                    type_line: type_line.map(str::to_string),
                    text: text.map(str::to_string),
                    power: size.map(str::to_string),
                    toughness: size.map(str::to_string),
                    art: None,
                }),
            };
            slip_detail(&slip, art.as_ref())
        };
        let custom = |type_line, text, size| drawn(None, type_line, text, size);
        let kind = Some("Token Creature — Beast");
        assert_eq!(
            custom(kind, Some("Trample\nHaste"), Some("3")),
            "Token Creature - Beast 3/3: Trample Haste"
        );
        assert_eq!(custom(kind, None, None), "Token Creature - Beast");
        assert_eq!(custom(None, Some("Haste"), None), "Haste");
        assert_eq!(custom(None, None, None), "");
        assert_eq!(custom(kind, Some(&"x".repeat(500)), None).len(), 80);
        // Whose art it prints outlives whatever has to be cut.
        let art = |card: &str, number: &str| {
            Some(ArtLabel {
                card: card.into(),
                printing: format!("M11 #{number}"),
            })
        };
        assert_eq!(
            drawn(art("Beast", "174"), kind, Some("Trample"), Some("3")),
            "Token Creature - Beast 3/3: Trample (art: Beast M11 #174)"
        );
        assert_eq!(
            drawn(art("Beast", "174"), None, None, None),
            "(art: Beast M11 #174)"
        );
        let long = "Asmoranomardicadaistinaculdacar";
        let text = "x".repeat(500);
        let details = ["174", "175"].map(|n| drawn(art(long, n), kind, Some(&text), None));
        assert_ne!(details[0], details[1]);
        assert!(
            details[0].starts_with("Token Creature - Beast: xx"),
            "{details:?}"
        );
        assert!(details[0].ends_with(" M11 #174)"), "{details:?}");
        assert_eq!(details[0].chars().count(), MAX_LINE_CHARS);
        for helper in HelperSlip::ALL {
            let slip = SlipRequest {
                helper: Some(helper.id().to_string()),
                custom: None,
            };
            assert_eq!(slip_detail(&slip, None), helper.summary());
        }
    }
}
