//! Visual card scanner: identify a photographed card from a perceptual hash.
//!
//! `POST /api/games/{game}/scan` — the browser detects + crops a card, computes its
//! 256-bit pHash on-device (`web/src/lib/scan/phash.ts`, the byte-for-byte twin of the
//! reference hasher) and sends **only** such fingerprints (and the set line it read) — never the image. The
//! server runs a Hamming scan against the in-memory fingerprint index
//! ([`crate::catalog::fingerprints`]) and returns the nearest catalog printings, ranked.
//! A fingerprint is a small, non-reversible vector, so the photo never leaves the device.
//!
//! Auth-gated (scanning builds a signed-in user's collection, and it keeps the per-user
//! rate limiter able to cover it) and `no-store`.

use std::collections::HashSet;

use axum::{Json, extract::State};
use sea_orm::DatabaseConnection;
use serde::{Deserialize, Serialize};

use crate::auth::extractor::AuthUser;
use crate::catalog::fingerprints::{self, FingerprintIndex, ScanHit};
use crate::error::AppError;
use crate::extract::{JsonBody, Path};
use crate::handlers::shared::{CardResponse, require_game};
use crate::phash::PHASH_BYTES;
use crate::state::AppState;

/// Hard cap on the requested match count, independent of the server's default.
const MAX_SCAN_TOP_K: u32 = 25;

/// Hard cap on how many fingerprints one scan may carry — the client pools two frames, each
/// hashed under a grid of geometric corrections and both ways up (56 in all). Bounds the
/// per-request match work (index × N, ~20 ms).
const MAX_SCAN_FINGERPRINTS: usize = 64;

/// Hard cap on the printing fingerprints of one scan — the client sends 8 (two frames, two
/// framings, both ways up).
const MAX_PRINTING_FINGERPRINTS: usize = 16;

/// Longest set code / collector number a printing hint may carry — comfortably past any
/// stored one, so a longer value is garbage rather than a misread.
const MAX_HINT_CHARS: usize = 16;

/// The `code` of the 404 answered while this instance has no fingerprint index. A wire
/// contract: the client tells "no scanner here" from any other 404 by it.
const SCANNER_UNAVAILABLE: &str = "scanner_unavailable";

/// A scan request: the client-computed fingerprint(s) and how many matches to return.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ScanRequest {
    /// One or more 256-bit perceptual hashes (32 bytes each): the cropped card plus a
    /// few small geometric variants (rotations / inset corrections) the client tries, so
    /// a residually-rotated or loosely-cropped scan still matches the tight, upright
    /// reference. The server scores each card on the mean of its four closest ones (all of
    /// them, when there are fewer), so several near variants count for more than one lucky one.
    pub fingerprints: Vec<Vec<u8>>,
    /// Up to 16 more hashes of the same card, for telling its printings apart. The scanner
    /// contrast-equalises `fingerprints`, which finds the card in a poor photo but washes out
    /// the faint differences between printings of one artwork; these are plain. Each match
    /// then carries a `printing_distance`; which matches come back, their `distance` and their
    /// order are the same with or without them.
    #[serde(default)]
    pub printing_fingerprints: Option<Vec<Vec<u8>>>,
    /// How many ranked matches to return (clamped to `[1, 25]`); absent = the server
    /// default (`FINGERPRINT_TOP_K`).
    #[serde(default)]
    pub top_k: Option<u32>,
    /// The set code read off the card, any case. Only used together with
    /// `collector_number`: when the printing they name — or, failing that, another printing
    /// of the same card — looks like the scan but was cut off by `top_k`, it is added to the
    /// matches (which may then be one longer). It never adds a card the fingerprints don't
    /// support, and never changes a distance or the order.
    #[serde(default)]
    pub set_code: Option<String>,
    /// The collector number read off the card, any case, with or without zero padding. See
    /// `set_code`.
    #[serde(default)]
    pub collector_number: Option<String>,
}

/// One ranked scan match.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ScanMatch {
    /// The matched printing.
    pub card: CardResponse,
    /// Which face of the printing matched: `0` for the front (or a single-faced card), else
    /// the position in `card.faces` of the face that was scanned.
    pub face_index: i32,
    /// Hamming distance (0..=256) between the scan and this card's fingerprint — the mean
    /// over the four closest fingerprints sent, rounded; smaller is a closer visual match. Surfaced so the client can flag a low-confidence
    /// result or present a chooser among near-ties.
    pub distance: u32,
    /// Hamming distance (0..=256) between this card's fingerprint and the request's
    /// `printing_fingerprints` — the mean over the closest two, rounded. Absent when the
    /// request sent none. Only comparable with other matches' `printing_distance`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub printing_distance: Option<u32>,
}

/// The scan response: ranked matches, nearest first — empty when nothing is within the
/// confidence radius (a scan of something not in the catalog).
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ScanResponse {
    pub data: Vec<ScanMatch>,
}

/// Check the byte length of each fingerprint sent.
fn parse_fingerprints(sent: &[Vec<u8>]) -> Result<Vec<[u8; PHASH_BYTES]>, AppError> {
    sent.iter()
        .map(|fp| {
            fp.as_slice().try_into().map_err(|_| {
                AppError::Validation(format!(
                    "each fingerprint must be exactly {PHASH_BYTES} bytes"
                ))
            })
        })
        .collect()
}

/// A set code + collector number read off the card, as the printing lookup compares them.
#[derive(Debug, PartialEq, Eq)]
struct PrintingHint {
    /// Lower-cased, as stored.
    set_code: String,
    /// The spellings to compare with the stored column, raw — see [`number_spellings`].
    numbers: Vec<String>,
}

impl PrintingHint {
    /// Validate and normalise the optional hint fields; `None` unless both are present and
    /// non-blank (one alone names no printing).
    fn from_request(
        set_code: Option<&str>,
        collector_number: Option<&str>,
    ) -> Result<Option<Self>, AppError> {
        let set_code = hint_field("set_code", set_code)?;
        let number = hint_field("collector_number", collector_number)?;
        Ok(set_code.zip(number).map(|(set_code, number)| Self {
            set_code: set_code.to_lowercase(),
            numbers: number_spellings(number),
        }))
    }
}

/// One hint field, trimmed; blank is absent. Over-long or carrying control characters (a
/// NUL is a Postgres error) is a 422.
fn hint_field<'a>(name: &str, value: Option<&'a str>) -> Result<Option<&'a str>, AppError> {
    let Some(value) = value.map(str::trim).filter(|v| !v.is_empty()) else {
        return Ok(None);
    };
    if value.chars().count() > MAX_HINT_CHARS || value.chars().any(char::is_control) {
        return Err(AppError::Validation(format!(
            "{name} must be at most {MAX_HINT_CHARS} printable characters"
        )));
    }
    Ok(Some(value))
}

/// The spellings a read collector number is looked up under. Numbers are stored unpadded
/// with their letter in either case (`12a`, `AFR-12`), so: as read, without its zero
/// padding, and both in each case. Raw spellings rather than `LOWER(column)`, which the
/// index can't seek.
fn number_spellings(number: &str) -> Vec<String> {
    let unpadded = number.trim_start_matches('0');
    // Only padding in front of a digit is padding: "0" and "0a" are numbers of their own.
    let unpadded = if unpadded.starts_with(|c: char| c.is_ascii_digit()) {
        unpadded
    } else {
        number
    };
    let mut spellings: Vec<String> = [number, unpadded]
        .into_iter()
        .flat_map(|n| {
            [
                n.to_string(),
                n.to_ascii_lowercase(),
                n.to_ascii_uppercase(),
            ]
        })
        .collect();
    spellings.sort();
    spellings.dedup();
    spellings
}

/// The one hit a printing hint adds to a full candidate list: the printing it names, else
/// the closest other printing of the same card, when it lies within `max_distance` but
/// `top_k` cut it off. `None` when the list already shows that printing, or shows the same
/// card and the exact printing has no visual support — OCR misreads digits, so the hint
/// only surfaces what the fingerprints support, it never fabricates a match.
async fn hinted_hit(
    db: &DatabaseConnection,
    index: &FingerprintIndex,
    game: &str,
    queries: &[[u8; PHASH_BYTES]],
    max_distance: u32,
    hits: &[ScanHit],
    hint: &PrintingHint,
) -> Result<Option<ScanHit>, AppError> {
    let listed = |ids: &HashSet<String>| hits.iter().any(|hit| ids.contains(&hit.external_id));
    let within = |ids: &HashSet<String>| {
        index
            .nearest_among(game, queries, ids)
            .filter(|hit| hit.distance <= max_distance)
    };

    let exact = fingerprints::printings_numbered(db, game, &hint.set_code, &hint.numbers).await?;
    if exact.is_empty() || listed(&exact) {
        return Ok(None);
    }
    if let Some(hit) = within(&exact) {
        return Ok(Some(hit));
    }
    let siblings = fingerprints::sibling_printings(db, game, &exact).await?;
    if listed(&siblings) {
        return Ok(None);
    }
    Ok(within(&siblings))
}

/// Scan a card
///
/// `POST /api/games/{game}/scan` — identify a card from its perceptual hash.
#[utoipa::path(
    post,
    path = "/api/games/{game}/scan",
    tag = "Cards",
    security(("api_key" = [])),
    params(("game" = String, Path, description = "Game id slug, e.g. `mtg`")),
    request_body = ScanRequest,
    responses(
        (status = 200, description = "Ranked matches nearest first (empty when nothing is within the confidence radius).", body = ScanResponse),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Unknown game, or the visual scanner is not available on this instance (`code: scanner_unavailable`)."),
        (status = 422, description = "No fingerprints, too many, a fingerprint of the wrong byte length, or an over-long `set_code` / `collector_number`."),
    ),
)]
pub async fn scan_cards(
    State(state): State<AppState>,
    AuthUser(_user): AuthUser,
    Path(game): Path<String>,
    JsonBody(payload): JsonBody<ScanRequest>,
) -> Result<Json<ScanResponse>, AppError> {
    require_game(&game)?;

    if payload.fingerprints.is_empty() || payload.fingerprints.len() > MAX_SCAN_FINGERPRINTS {
        return Err(AppError::Validation(format!(
            "send between 1 and {MAX_SCAN_FINGERPRINTS} fingerprints"
        )));
    }
    let queries = parse_fingerprints(&payload.fingerprints)?;
    let printing_fingerprints = payload.printing_fingerprints.as_deref().unwrap_or_default();
    if printing_fingerprints.len() > MAX_PRINTING_FINGERPRINTS {
        return Err(AppError::Validation(format!(
            "send at most {MAX_PRINTING_FINGERPRINTS} printing_fingerprints"
        )));
    }
    let printing_queries = parse_fingerprints(printing_fingerprints)?;

    let hint = PrintingHint::from_request(
        payload.set_code.as_deref(),
        payload.collector_number.as_deref(),
    )?;

    let index = state.fingerprint_index();
    if index.is_empty() {
        // No index built / imported yet — distinct from "matched nothing" so the client
        // can tell "scanner unavailable here" apart from "this card isn't recognised".
        return Err(AppError::CodedNotFound {
            code: SCANNER_UNAVAILABLE,
            message: "the visual scanner is not available on this instance yet".to_string(),
        });
    }

    let top_k = payload
        .top_k
        .map(|k| k.clamp(1, MAX_SCAN_TOP_K))
        .unwrap_or(state.config.fingerprint_top_k) as usize;
    let max_distance = state.config.fingerprint_max_distance;

    // The ranked nearest neighbours within the candidate radius (`FINGERPRINT_MAX_DISTANCE`);
    // beyond it a hit is more likely garbage than the card. The client shows the whole
    // ranked list as pickable candidates after a manual capture, so even a weak-but-
    // plausible match is offered (the user picks the right one) rather than dropped.
    let mut hits: Vec<ScanHit> = index
        .nearest(&game, &queries, top_k)
        .into_iter()
        .filter(|hit| hit.distance <= max_distance)
        .collect();
    if hits.is_empty() {
        return Ok(Json(ScanResponse { data: Vec::new() }));
    }

    // A full list may have cut off the printing the client read off the card. (A list short
    // of `top_k` already holds everything within the radius, so there is nothing to look
    // up.) Whatever `top_k` cut ranks after everything it kept, so appending keeps order.
    if let Some(hint) = &hint
        && hits.len() == top_k
        && let Some(hit) = hinted_hit(
            &state.db,
            &index,
            &game,
            &queries,
            max_distance,
            &hits,
            hint,
        )
        .await?
    {
        hits.push(hit);
    }

    // Dress each hit with its full card detail (one query), preserving the ranked order.
    let external_ids: Vec<String> = hits.iter().map(|hit| hit.external_id.clone()).collect();
    let cards = fingerprints::cards_by_external_id(&state.db, &game, external_ids).await?;
    let data: Vec<ScanMatch> = hits
        .into_iter()
        .filter_map(|hit| {
            cards.get(&hit.external_id).cloned().map(|card| ScanMatch {
                card: CardResponse::from(card),
                face_index: hit.face_index,
                distance: hit.distance,
                printing_distance: hit.printing_distance(&printing_queries),
            })
        })
        .collect();

    Ok(Json(ScanResponse { data }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_spellings_cover_padding_and_case() {
        assert_eq!(number_spellings("012a"), ["012A", "012a", "12A", "12a"]);
        assert_eq!(number_spellings("145"), ["145"]);
        // A zero that isn't padding is kept.
        assert_eq!(number_spellings("0"), ["0"]);
        assert_eq!(number_spellings("AFR-12"), ["AFR-12", "afr-12"]);
    }

    #[test]
    fn a_hint_needs_both_fields_and_is_bounded() {
        let hint = |set, number| PrintingHint::from_request(set, number);
        assert_eq!(hint(None, None).unwrap(), None);
        assert_eq!(hint(Some("lea"), None).unwrap(), None);
        assert_eq!(hint(Some(" "), Some("1")).unwrap(), None);
        assert_eq!(
            hint(Some(" LEA "), Some("001")).unwrap(),
            Some(PrintingHint {
                set_code: "lea".into(),
                numbers: vec!["001".into(), "1".into()],
            })
        );
        let long = "9".repeat(MAX_HINT_CHARS + 1);
        assert!(hint(Some("lea"), Some(&long)).is_err());
        assert!(hint(Some(&long), None).is_err());
        assert!(hint(Some("l\0a"), Some("1")).is_err());
    }
}
