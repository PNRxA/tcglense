//! How the table talks about itself: the phrasing helpers every action shares, and the
//! two bookkeeping functions that append to [`RoomState::log`] and keep it capped.
//!
//! The log is public — every seat and every spectator reads the same lines — so the two
//! naming helpers here are the seam that keeps hidden information hidden. A card the table
//! was never shown is "a card"; a face-down permanent is "a face-down card".
//!
//! **One hidden-label helper.** Every log line that names a card goes through
//! [`hidden_label`] (the card as it stands) or [`move_label`] (the card as it crosses
//! zones, which decides on the source and destination instead). No arm may format
//! `card.def.name` into a log line itself: the one exception is `cards::reveal`, where
//! naming the card *is* the action, and it names it only in the `revealed: true`
//! branch. A new action that can name a card is a new caller of these two, never a new
//! rule — the view (`view::card_view`) hides exactly what they hide, and the two must stay
//! in step.

use chrono::{DateTime, Utc};

use crate::play::types::{CardInstance, LogEntry, LogKind, MAX_LOG, RoomState, SeatId, Zone};

/// How the log may call one card: by its name, or — when the table was not shown it — by a
/// placeholder. Built only by [`card_label`] and [`move_label`], so a batch line that wants to
/// know whether *every* card may be named asks the same rule a single line does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Label {
    /// "a card" / "a face-down card".
    Hidden(&'static str),
    Named(String),
}

impl Label {
    pub(super) fn text(&self) -> &str {
        match self {
            Label::Hidden(placeholder) => placeholder,
            Label::Named(name) => name,
        }
    }
}

/// How the log names a card *where it sits*: anything the table has not been shown is
/// unnamed. A face-down permanent is "a face-down card" (everyone can see something is
/// there); a card in a hand that its seat has not `revealed`, and any library card, are
/// "a card". Everything else — the battlefield face up, a graveyard, exile, the command
/// zone — is public, and named.
pub(super) fn card_label(card: &CardInstance) -> Label {
    match card.zone {
        Zone::Battlefield if card.face_down => Label::Hidden("a face-down card"),
        Zone::Hand if !card.revealed => Label::Hidden("a card"),
        Zone::Library => Label::Hidden("a card"),
        _ => Label::Named(card.def.name.clone()),
    }
}

/// [`card_label`] as text, for a line about one card.
pub(super) fn hidden_label(card: &CardInstance) -> String {
    card_label(card).text().to_string()
}

pub(super) fn zone_label(zone: Zone) -> &'static str {
    match zone {
        Zone::Command => "command zone",
        other => other.as_str(),
    }
}

pub(super) fn cards_phrase(n: usize) -> String {
    if n == 1 {
        "1 card".to_string()
    } else {
        format!("{n} cards")
    }
}

/// Append one entry, minting its room-monotonic id.
pub(super) fn push_log(
    state: &mut RoomState,
    now: DateTime<Utc>,
    kind: LogKind,
    seat: Option<SeatId>,
    text: String,
) {
    let id = state.next_log_id;
    state.next_log_id = state.next_log_id.wrapping_add(1);
    state.log.push(LogEntry {
        id,
        at: now,
        kind,
        seat,
        text,
    });
}

/// Trim the log to `MAX_LOG` and answer the index of the first entry this call appended —
/// computed *after* the trim, so `state.log[log_from..]` is exactly the new entries.
pub(super) fn settle_log(state: &mut RoomState, len_before: usize) -> usize {
    let added = state.log.len().saturating_sub(len_before);
    if state.log.len() > MAX_LOG {
        let excess = state.log.len() - MAX_LOG;
        state.log.drain(0..excess);
    }
    state.log.len().saturating_sub(added)
}

/// How the log names a card that moved, without leaking what nobody was shown — the
/// crossing-zones half of [`card_label`]: a card whose source *and* destination are both
/// hidden (or that is going face down) was never shown to the table and stays "a card",
/// while one landing somewhere public is named, because everyone is about to see it.
pub(super) fn move_label(
    name: &str,
    from: Zone,
    to: Zone,
    was_face_down: bool,
    going_face_down: bool,
) -> Label {
    let hidden_source = matches!(from, Zone::Library | Zone::Hand) || was_face_down;
    let hidden_destination = matches!(to, Zone::Library | Zone::Hand);
    if going_face_down || (hidden_source && hidden_destination) {
        Label::Hidden("a card")
    } else {
        Label::Named(name.to_string())
    }
}

/// The one-card move line, byte-identical for `move_card`, `move_library_card` and a
/// `move_cards` batch of one.
pub(super) fn move_text(who: &str, label: &Label, to: Zone) -> String {
    format!("{who} moved {} to the {}", label.text(), zone_label(to))
}

// ---------- Batches ----------
//
// A batch action (`move_cards`, `tap_cards`, `counter_cards`) writes **one** line for all its
// cards, built from the very labels a single line would use: it names the cards only when
// *every* label is a name and there are at most [`NAMED_BATCH_CAP`] of them; otherwise it
// gives a count. So one hidden card anywhere in the batch makes the whole line a count — a
// list that named the rest would say which card was the hidden one by elimination.

/// The most cards a batch line names before it falls back to a count.
pub(super) const NAMED_BATCH_CAP: usize = 6;

/// "Forest", "Forest and Island", "Forest, Island and Swamp" — when every label is a name and
/// there are 1..=[`NAMED_BATCH_CAP`] of them; `None` otherwise (the caller says a count).
pub(super) fn name_list(labels: &[Label]) -> Option<String> {
    if labels.is_empty() || labels.len() > NAMED_BATCH_CAP {
        return None;
    }
    let names: Vec<&str> = labels
        .iter()
        .map(|label| match label {
            Label::Named(name) => Some(name.as_str()),
            Label::Hidden(_) => None,
        })
        .collect::<Option<_>>()?;
    Some(match names.split_last() {
        Some((last, [])) => (*last).to_string(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => String::new(),
    })
}

/// The one line of a `move_cards` batch. One card is exactly [`move_text`]; a few public cards
/// are named ([`name_list`]); anything else is a count, and — when every card left the same
/// zone, `from` — where they came from (zone sizes are public, so this says nothing new).
pub(super) fn batch_move_text(who: &str, labels: &[Label], from: Option<Zone>, to: Zone) -> String {
    if let [label] = labels {
        return move_text(who, label, to);
    }
    let to = zone_label(to);
    if let Some(names) = name_list(labels) {
        return format!("{who} moved {names} to the {to}");
    }
    let count = cards_phrase(labels.len());
    match from {
        Some(from) => format!(
            "{who} moved {count} from their {} to the {to}",
            zone_label(from)
        ),
        None => format!("{who} moved {count} to the {to}"),
    }
}

/// How a batch line over cards *where they sit* names them: the names when [`name_list`]
/// allows, else a count ("6 cards").
pub(super) fn batch_targets(labels: &[Label]) -> String {
    name_list(labels).unwrap_or_else(|| cards_phrase(labels.len()))
}
