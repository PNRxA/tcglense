//! The **deck seal** at the MCP endpoint: while the caller's AI assistant plays a game against
//! them at the online table, no tool call or resource read on the caller's credential reveals
//! a deck in play against it (the rule — which decks, and what lifts it — is
//! `handlers::tools::play::seal`). It covers every credential `/api/mcp` takes (an MCP-audience
//! `tcgo_` token or a `tcgl_` key); REST and the SPA never consult it, so the user's own reads
//! are untouched.
//!
//! **One seam, resolved once per call.** `server.rs` resolves a [`DeckSeal`] for the caller
//! before every tool call and resource read (one indexed probe that finds nothing for almost
//! every account) and hands it to the tool in its `ToolContext`. It is then enforced in three
//! places, and only these:
//!
//! 1. **A deck the call names** — the dispatch walks the call's raw arguments, at any depth, for
//!    every key in [`DECK_ARGUMENTS`] and refuses the whole call ([`DeckSeal::check_arguments`])
//!    before the tool runs, reads or writes. Every deck tool addresses its deck by one of these
//!    keys (a snapshot always beside its `deck_id`), so a new tool that takes a `deck_id` is
//!    covered without a line of its own; `mcp::server`'s tests walk every tool's input schema
//!    and fail on a deck-ish property this list does not name. The deck resource read is the
//!    same check on the URI's id.
//! 2. **A listing** — `list_decks`, `get_public_profile` and the resources list show a sealed
//!    deck as its header only (`DeckSummary::listed_for` → `ListedDeck::InPlay`: no card count,
//!    colours, commanders, value or description).
//! 3. **A fold across the caller's decks** — `find_decks_with_card` leaves the caller's sealed
//!    decks out of the search (and says which, whatever the card); `get_needed_cards` /
//!    `get_buy_list` from the decks and `get_shared_cards` over all decks or a folder refuse
//!    ([`DeckSeal::check_fold`]) while one of the caller's own decks is sealed — their answer
//!    folds every deck together (a deck's share of a shortfall is computed against all of
//!    them), so leaving one out cleanly would mean threading the seal through the REST cores.
//!
//! The refusal is a tool error (`isError`) that says the deck is in play and readable again
//! when the game ends — never "not found": the assistant already knows the deck exists, from
//! the table's `deck_name`.

use rmcp::model::JsonObject;
use serde_json::Value;

use crate::error::AppError;
use crate::handlers::tools::play::seal::{SealedDeck, sealed_decks_for};
use crate::state::AppState;

use super::tools::ToolFailure;

/// Every argument key that names a deck, at any depth of a call's arguments. A tool that
/// addresses a deck must use one of these (pinned by `server`'s schema walk).
pub const DECK_ARGUMENTS: &[&str] = &["deck_id", "other_deck_id", "deck_ids"];

/// The words every seal refusal carries (tests and the instructions match on them).
pub const IN_PLAY: &str = "is in play against you";

/// The decks sealed for one call's caller.
#[derive(Debug, Default)]
pub struct DeckSeal {
    decks: Vec<SealedDeck>,
}

impl DeckSeal {
    /// The seal for `user_id`'s calls right now.
    pub async fn resolve(state: &AppState, user_id: i32) -> Result<Self, AppError> {
        Ok(Self {
            decks: sealed_decks_for(state, user_id).await?,
        })
    }

    /// The sealed deck `deck_id`, if it is one.
    pub fn get(&self, deck_id: i32) -> Option<&SealedDeck> {
        self.decks.iter().find(|deck| deck.deck_id == deck_id)
    }

    /// Whether `deck_id` is sealed.
    pub fn is_sealed(&self, deck_id: i32) -> bool {
        self.get(deck_id).is_some()
    }

    /// Refuse a call that names `deck_id`, if it is sealed.
    pub fn check(&self, deck_id: i32) -> Result<(), ToolFailure> {
        match self.get(deck_id) {
            Some(deck) => Err(ToolFailure::new(refusal(deck))),
            None => Ok(()),
        }
    }

    /// Refuse a call whose arguments name a sealed deck anywhere (see [`DECK_ARGUMENTS`]).
    pub fn check_arguments(&self, arguments: Option<&JsonObject>) -> Result<(), ToolFailure> {
        if self.decks.is_empty() {
            return Ok(());
        }
        let mut named = Vec::new();
        if let Some(arguments) = arguments {
            for (key, value) in arguments {
                named_decks(key, value, &mut named);
            }
        }
        named
            .into_iter()
            .try_for_each(|deck_id| self.check(deck_id))
    }

    /// The caller's own sealed decks (`user_id`'s), lowest id first.
    pub fn own(&self, user_id: i32) -> Vec<i32> {
        self.decks
            .iter()
            .filter(|deck| deck.owner_id == Some(user_id))
            .map(|deck| deck.deck_id)
            .collect()
    }

    /// Refuse a read that folds the caller's decks together while one of them is sealed.
    pub fn check_fold(&self, user_id: i32) -> Result<(), ToolFailure> {
        match self
            .decks
            .iter()
            .find(|deck| deck.owner_id == Some(user_id))
        {
            Some(deck) => Err(ToolFailure::new(format!(
                "this reads across the user's decks, and deck {} {IN_PLAY} at play table {}: \
                 while that game is on, nothing that folds it in can be answered. Ask again \
                 when the game ends (or the table is closed).",
                deck.deck_id, deck.room_code
            ))),
            None => Ok(()),
        }
    }
}

/// The refusal for a call that names sealed deck `deck`.
fn refusal(deck: &SealedDeck) -> String {
    format!(
        "deck {} {IN_PLAY} at play table {}, so this connection can't read or change it while \
         that game is on — play from what your own seat sees. It can be read again when the \
         game ends (or the table is closed).",
        deck.deck_id, deck.room_code
    )
}

/// Every deck id `value` names under one of [`DECK_ARGUMENTS`] (`key` is its own key), at any
/// depth: an integer, or an array of them. A value that is not an id is left to the tool's own
/// validation.
fn named_decks(key: &str, value: &Value, out: &mut Vec<i32>) {
    if DECK_ARGUMENTS.contains(&key) {
        match value {
            Value::Array(items) => out.extend(items.iter().filter_map(as_deck_id)),
            other => out.extend(as_deck_id(other)),
        }
    }
    match value {
        Value::Object(map) => {
            for (key, inner) in map {
                named_decks(key, inner, out);
            }
        }
        Value::Array(items) => {
            for item in items {
                named_decks("", item, out);
            }
        }
        _ => {}
    }
}

/// An id as a number — or as a numeric string, in case a tool's input ever reads one leniently
/// (refusing too much here costs nothing; refusing too little leaks).
fn as_deck_id(value: &Value) -> Option<i32> {
    match value {
        Value::String(text) => text.trim().parse().ok(),
        other => other.as_i64().and_then(|id| i32::try_from(id).ok()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sealed(deck_id: i32, owner: i32) -> SealedDeck {
        SealedDeck {
            deck_id,
            owner_id: Some(owner),
            room_code: "ABC234".to_string(),
        }
    }

    fn seal() -> DeckSeal {
        DeckSeal {
            decks: vec![sealed(7, 1), sealed(9, 2)],
        }
    }

    fn args(value: Value) -> JsonObject {
        value.as_object().cloned().expect("object")
    }

    #[test]
    fn a_named_deck_is_found_at_any_depth_and_in_any_deck_key() {
        let seal = seal();
        for refused in [
            json!({ "deck_id": 7 }),
            json!({ "deck_id": 1, "other_deck_id": 9 }),
            json!({ "deck_ids": [3, 7] }),
            json!({ "players": [{ "name": "a" }, { "deck_id": 9 }] }),
            json!({ "outer": { "inner": { "deck_id": 7 } } }),
            json!({ "deck_id": "7" }),
        ] {
            let failure = seal
                .check_arguments(Some(&args(refused.clone())))
                .expect_err("sealed");
            assert!(failure.0.contains(IN_PLAY), "{refused}: {}", failure.0);
            assert!(failure.0.contains("ABC234"), "{}", failure.0);
            assert!(!failure.0.contains("not found"), "{}", failure.0);
        }
        for allowed in [
            json!({ "deck_id": 8 }),
            json!({ "deck_ids": [1, 2] }),
            json!({ "card_id": 7, "id": 9, "snapshot_id": 7 }),
            json!({ "deck_id": 4_294_967_303_i64 }),
            json!({}),
        ] {
            assert!(
                seal.check_arguments(Some(&args(allowed.clone()))).is_ok(),
                "{allowed}"
            );
        }
        assert!(seal.check_arguments(None).is_ok());
        assert!(
            DeckSeal::default()
                .check_arguments(Some(&args(json!({ "deck_id": 7 }))))
                .is_ok()
        );
    }

    #[test]
    fn a_fold_is_refused_only_over_the_callers_own_sealed_deck() {
        let seal = seal();
        assert_eq!(seal.own(1), vec![7]);
        assert!(seal.own(3).is_empty());
        let failure = seal.check_fold(2).expect_err("own deck 9 sealed");
        assert!(failure.0.contains("deck 9") && failure.0.contains(IN_PLAY));
        // Deck 7 is someone else's: it seals reads of it by id, not the caller's own folds.
        assert!(seal.check_fold(3).is_ok());
        assert!(DeckSeal::default().check_fold(1).is_ok());
    }
}
