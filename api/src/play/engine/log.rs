//! How the table talks about itself: the phrasing helpers every action shares, and the
//! two bookkeeping functions that append to [`RoomState::log`] and keep it capped.
//!
//! The log is public — every seat and every spectator reads the same lines — so the two
//! naming helpers here are the seam that keeps hidden information hidden. A card the table
//! was never shown is "a card"; a face-down permanent, and a face-down card in exile, is
//! "a face-down card".
//!
//! **One hidden-label helper.** Every log line that names a card goes through
//! [`hidden_label`] (the card as it stands) or [`move_label`] (the card as it crosses
//! zones, which decides on the source and destination instead). No arm may format
//! `card.def.name` into a log line itself: the exceptions are `cards::reveal`,
//! `hand::reveal_hand`, [`reveal_top_text`] (`reveal_top`), `cards::set_face_down` turning a
//! card face up, and `cards::clone_card` copying a face-down exiled card its looker may read
//! (the copy is a public token) — where naming the card *is* the action, and only in the
//! direction that makes it public. A hand card merely shown to one seat (`shown_to`,
//! `hand::show_hand`) is still hidden from the table, so the log still says "a card". A new
//! action that can name a card is a new caller of these two, never a new
//! rule — the view (`view::card_view`) hides exactly what they hide, and the two must stay
//! in step. The at-random actions (`engine::random`) are such callers: `random_from_hand`
//! names its picks through [`move_label`] (discard / exile — they land somewhere public) or
//! [`hidden_label`] after revealing them, and `random_card` draws only among graveyard / exile
//! cards the public may read (`view::sees_def` with no viewer — the same rule) and names the
//! pick through [`hidden_label`].

use std::collections::BTreeSet;

use chrono::{DateTime, Utc};

use crate::play::types::{
    CardInstance, LibraryEnd, LogEntry, LogKind, MAX_LOG, RoomState, SeatId, Zone,
};
use crate::play::view::sees_def;

/// How many cards one log line names before it says "and N more" — a 30-card mill or
/// reveal stays one bounded line (the MCP answers carry log lines under byte caps).
pub(super) const MAX_NAMED_IN_LINE: usize = 10;

/// How the log names a card *where it sits*: anything the table has not been shown is
/// unnamed. A face-down permanent is "a face-down card" (everyone can see something is
/// there); a card in a hand that its seat has not `revealed` (shown to one seat by
/// `show_hand` or not — the log is public), any library card and any sideboard card are
/// "a card". A face-down card in exile is "a face-down card" too — even the seat that may
/// look at it is not the table. Everything else — the battlefield face up, a graveyard,
/// exile face up, the command zone — is public, and named.
///
/// Decided by [`sees_def`] — the view's one readability rule — for the public (a spectator,
/// `viewer: None`, so a `shown_to` grant never counts) with no library top shown (the log
/// never names a library card through this helper; `reveal_top_text` is the deliberate
/// exception), so the log and the view cannot drift apart.
pub(super) fn hidden_label(card: &CardInstance) -> String {
    public_name(card).unwrap_or_else(|| {
        if card.face_down && matches!(card.zone, Zone::Battlefield | Zone::Exile) {
            "a face-down card".to_string()
        } else {
            "a card".to_string()
        }
    })
}

/// The card's name when the log may say it — the public view reads it (`sees_def` for no
/// viewer) — else `None`. The one rule behind [`hidden_label`], which a batch line
/// (`tap_cards`, `counter_cards`) asks too, so it can tell a name from a placeholder.
pub(super) fn public_name(card: &CardInstance) -> Option<String> {
    sees_def(card, None, &BTreeSet::new()).then(|| card.def.name.clone())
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
/// crossing-zones half of [`hidden_label`]: a card whose source *and* destination are both
/// hidden — a library, a hand, a sideboard — (or that is going face down: onto the
/// battlefield or into exile) was never shown to the table and stays "a card", while one
/// landing somewhere public is named, because everyone is about to see it. `was_face_down`
/// covers both face-down zones: a face-down exiled card is a hidden source, so it is "a card"
/// into a hand, a library or a sideboard and named into a graveyard, the command zone, or
/// face up onto the battlefield or into exile.
pub(super) fn move_label(
    name: &str,
    from: Zone,
    to: Zone,
    was_face_down: bool,
    going_face_down: bool,
) -> String {
    move_name(name, from, to, was_face_down, going_face_down)
        .unwrap_or_else(|| "a card".to_string())
}

/// The moving card's name when [`move_label`] may say it, else `None` — the one rule behind
/// it, which a `move_cards` batch line asks too, so it can tell a name from "a card".
pub(super) fn move_name(
    name: &str,
    from: Zone,
    to: Zone,
    was_face_down: bool,
    going_face_down: bool,
) -> Option<String> {
    let hidden_source =
        matches!(from, Zone::Library | Zone::Hand | Zone::Sideboard) || was_face_down;
    let hidden_destination = matches!(to, Zone::Library | Zone::Hand | Zone::Sideboard);
    (!(going_face_down || (hidden_source && hidden_destination))).then(|| name.to_string())
}

/// `1st`, `2nd`, `3rd`, `4th`, … `11th`, `12th`, `13th`, … `21st`, `22nd`, `23rd`, `111th`.
pub(super) fn ordinal(n: usize) -> String {
    let suffix = match (n % 10, n % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

/// Where in a library (of `len` cards, the moved one included) a card landed at `index` —
/// the end of "put a card … their library": `on top of`, `on the bottom of`, or
/// `7th from the top of`. The *actual* landing place, so a clamped position that ends up last
/// reads "on the bottom".
pub(super) fn library_position_phrase(index: usize, len: usize) -> String {
    if index == 0 {
        "on top of".to_string()
    } else if index + 1 >= len {
        "on the bottom of".to_string()
    } else {
        format!("{} from the top of", ordinal(index + 1))
    }
}

/// `A, B, C`, or past [`MAX_NAMED_IN_LINE`] `A, …, J and 20 more`.
pub(super) fn name_list(names: &[String]) -> String {
    if names.len() <= MAX_NAMED_IN_LINE {
        return names.join(", ");
    }
    format!(
        "{} and {} more",
        names[..MAX_NAMED_IN_LINE].join(", "),
        names.len() - MAX_NAMED_IN_LINE
    )
}

/// `the top card` / `the bottom 3 cards`.
fn end_phrase(end: LibraryEnd, n: usize) -> String {
    let end = match end {
        LibraryEnd::Top => "top",
        LibraryEnd::Bottom => "bottom",
    };
    if n == 1 {
        format!("the {end} card")
    } else {
        format!("the {end} {n} cards")
    }
}

/// The one line of a no-look `move_from_library`. `labels` are the moved cards in the order
/// they left, each already through [`move_label`] (library → `to`): a public destination
/// (graveyard, exile, the battlefield face up) names them — at most [`MAX_NAMED_IN_LINE`] —
/// a hidden one (the hand, the battlefield or exile face down) gives only the count. `asked` is the
/// request's `n`, for the empty-library line.
pub(super) fn library_move_text(
    who: &str,
    end: LibraryEnd,
    to: Zone,
    face_down: bool,
    asked: u32,
    labels: &[String],
) -> String {
    if labels.is_empty() {
        let what = cards_phrase(asked as usize);
        return match to {
            Zone::Exile => format!("{who} tried to exile {what} from an empty library"),
            Zone::Battlefield => {
                format!("{who} tried to put {what} from an empty library onto the battlefield")
            }
            other => format!(
                "{who} tried to put {what} from an empty library into their {}",
                zone_label(other)
            ),
        };
    }
    let what = format!("{} of their library", end_phrase(end, labels.len()));
    let line = match to {
        Zone::Exile if face_down => format!("{who} exiled {what} face down"),
        Zone::Exile => format!("{who} exiled {what}"),
        Zone::Battlefield if face_down => {
            format!("{who} put {what} onto the battlefield face down")
        }
        Zone::Battlefield => format!("{who} put {what} onto the battlefield"),
        other => format!("{who} put {what} into their {}", zone_label(other)),
    };
    let hidden = face_down || matches!(to, Zone::Hand | Zone::Library);
    if hidden {
        line
    } else {
        format!("{line}: {}", name_list(labels))
    }
}

/// The line of a `reveal_top` — the deliberate exception to "never format `def.name`", like
/// `cards::reveal`: the cards are being shown to the table, so naming them is the action.
/// `cards` top first; an empty slice is the "stopped revealing" line.
pub(super) fn reveal_top_text(who: &str, cards: &[&CardInstance]) -> String {
    if cards.is_empty() {
        return format!("{who} stopped revealing the top of their library");
    }
    let names: Vec<String> = cards.iter().map(|c| c.def.name.clone()).collect();
    format!(
        "{who} revealed {} of their library: {}",
        end_phrase(LibraryEnd::Top, cards.len()),
        name_list(&names)
    )
}

// ---------- Batches ----------
//
// A batch action (`move_cards`, `tap_cards`, `counter_cards`) writes **one** line for all its
// cards, from the very labels a single line would use — each `None` where [`public_name`] /
// [`move_name`] (the rules behind [`hidden_label`] / [`move_label`]) withhold the name. It names the cards only when *every* one may be named and
// there are at most [`NAMED_BATCH_CAP`]; otherwise it gives a count. So one hidden card
// anywhere in the batch makes the whole line a count — a list naming the rest would say which
// card was the hidden one by elimination. A batch of one logs exactly its single twin's line
// (the batch calls the single body for that).

/// The most cards a batch line names before it falls back to a count.
pub(super) const NAMED_BATCH_CAP: usize = 6;

/// "Forest", "Forest and Island", "Forest, Island and Swamp" — when every label is a name and
/// there are 1..=[`NAMED_BATCH_CAP`] of them; `None` otherwise (the caller says a count).
pub(super) fn batch_names(labels: &[Option<String>]) -> Option<String> {
    if labels.is_empty() || labels.len() > NAMED_BATCH_CAP {
        return None;
    }
    let names: Vec<&str> = labels
        .iter()
        .map(|label| label.as_deref())
        .collect::<Option<_>>()?;
    Some(match names.split_last() {
        Some((last, [])) => (*last).to_string(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => String::new(),
    })
}

/// How a batch line names cards: the names when [`batch_names`] allows, else a count.
pub(super) fn batch_targets(labels: &[Option<String>]) -> String {
    batch_names(labels).unwrap_or_else(|| cards_phrase(labels.len()))
}

/// Where a `move_cards` batch into a library put its block — the library half of
/// [`batch_move_text`]: the position phrase (`on top of`, `on the bottom of`, `3rd from the
/// top of`) and whose library (`their`, `Bob's`, `their owners'`).
pub(super) struct LibraryLanding {
    pub(super) position: String,
    pub(super) whose: String,
}

/// The one line of a `move_cards` batch of two or more (one card logs `move_card`'s own
/// line). A few public cards are named ([`batch_names`]); anything else is a count, and — when
/// every card left the same zone, `from`, with whose it was (`their`, `Bob's` — a looker moving
/// face-down cards out of another seat's exile — or `their owners'`) — where they came from
/// (zone sizes and owners are public, so this says nothing new). Into a library it says where,
/// as a single move does.
pub(super) fn batch_move_text(
    who: &str,
    labels: &[Option<String>],
    from: Option<(Zone, String)>,
    to: Zone,
    all_face_down: bool,
    library: Option<LibraryLanding>,
) -> String {
    let what = match (batch_names(labels), from) {
        (Some(names), _) => names,
        (None, Some((from, whose))) => format!(
            "{} from {whose} {}",
            cards_phrase(labels.len()),
            zone_label(from)
        ),
        (None, None) => cards_phrase(labels.len()),
    };
    match library {
        Some(LibraryLanding { position, whose }) if to == Zone::Library => {
            format!("{who} put {what} {position} {whose} library")
        }
        // As a single move says it: exile face down shows it went down (`what` is a count).
        _ if all_face_down && to == Zone::Exile => {
            format!("{who} moved {what} to the {} face down", zone_label(to))
        }
        _ => format!("{who} moved {what} to the {}", zone_label(to)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinals_and_library_positions() {
        let cases = [
            (1, "1st"),
            (2, "2nd"),
            (3, "3rd"),
            (4, "4th"),
            (10, "10th"),
            (11, "11th"),
            (12, "12th"),
            (13, "13th"),
            (21, "21st"),
            (22, "22nd"),
            (23, "23rd"),
            (101, "101st"),
            (111, "111th"),
            (112, "112th"),
        ];
        for (n, expected) in cases {
            assert_eq!(ordinal(n), expected);
        }
        assert_eq!(library_position_phrase(0, 1), "on top of");
        assert_eq!(library_position_phrase(0, 10), "on top of");
        assert_eq!(library_position_phrase(9, 10), "on the bottom of");
        assert_eq!(library_position_phrase(6, 10), "7th from the top of");
    }
}
