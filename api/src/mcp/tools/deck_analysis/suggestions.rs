//! The `suggestions` kind. Its core answers the **serialised body** the analytics cache
//! memoises (`owned_deck_suggestions_body` — the same key and bytes the REST read serves), so
//! this reads that body back through a narrow private mirror of the wire shape rather than
//! recomputing it or changing the cached form: only the fields the compact answer keeps are
//! declared, the rest of each full card payload is skipped while parsing.

use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::mcp::dto::CardLine;

use super::super::ToolFailure;

/// The `DeckSuggestions` wire fields this tool keeps.
#[derive(Debug, Deserialize)]
struct SuggestionsWire {
    format_key: Option<String>,
    format_label: Option<String>,
    color_identity: Option<Vec<String>>,
    commanders: Vec<CommanderWire>,
    candidate_count: i64,
    scanned_count: i64,
    cards: Vec<SuggestionCardWire>,
    top: Vec<String>,
    roles: Vec<SuggestionRoleWire>,
    unclassified_count: i64,
    caveats: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct CommanderWire {
    name: String,
}

#[derive(Debug, Deserialize)]
struct SuggestionCardWire {
    card: CardWire,
    edhrec_rank: i32,
    owned: i64,
    roles: Vec<String>,
}

/// The `Card` fields a [`CardLine`] carries.
#[derive(Debug, Deserialize)]
struct CardWire {
    id: String,
    name: String,
    set_code: String,
    collector_number: String,
    type_line: Option<String>,
    mana_cost: Option<String>,
    prices: PricesWire,
}

#[derive(Debug, Deserialize)]
struct PricesWire {
    usd: Option<String>,
    usd_foil: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SuggestionRoleWire {
    role: String,
    label: String,
    in_deck: i64,
    count: i64,
    card_ids: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct SuggestionsOut {
    /// The format legality was filtered by; `null` = not a tracked format, so no legality
    /// filter was applied.
    pub format_key: Option<String>,
    pub format_label: Option<String>,
    /// The colour identity candidates had to fit (WUBRG); `null` = no colour filter was
    /// applied (nothing to read a colour off), `[]` = colourless.
    pub color_identity: Option<Vec<String>>,
    /// The command-zone cards that identity is read from; empty when it is the deck's union.
    pub commanders: Vec<String>,
    /// Owned cards passing every filter (exact).
    pub candidate_count: i64,
    /// How many of those (most popular first) were classified into roles.
    pub scanned_count: i64,
    /// Every card `top` or a role names, once, most popular first.
    pub cards: Vec<SuggestionCardOut>,
    /// The most popular candidates overall, by `id` into `cards` (capped).
    pub top: Vec<String>,
    /// Every role, with the deck's own count beside the owned candidates filling it.
    pub roles: Vec<SuggestionRoleOut>,
    /// Scanned candidates filling no role.
    pub unclassified_count: i64,
    /// What the ranking is and isn't — EDHREC's global popularity, not synergy (never empty).
    pub caveats: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct SuggestionCardOut {
    #[serde(flatten)]
    pub card: CardLine,
    /// EDHREC's global rank (1 = most played).
    pub edhrec_rank: i32,
    /// Copies the user owns across every printing.
    pub owned: i64,
    pub roles: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct SuggestionRoleOut {
    pub role: String,
    pub label: String,
    /// Distinct cards in the deck already filling it.
    pub in_deck: i64,
    /// Scanned candidates filling it (exact).
    pub count: i64,
    /// Those candidates by `id` into `cards`, most popular first, capped.
    pub card_ids: Vec<String>,
    pub truncated: bool,
}

/// Project the suggestions body the core answered (the REST response's exact bytes).
pub fn project(body: &[u8]) -> Result<SuggestionsOut, ToolFailure> {
    let wire: SuggestionsWire = serde_json::from_slice(body)
        .map_err(|err| AppError::Internal(format!("parse deck suggestions: {err}")))?;
    Ok(SuggestionsOut {
        format_key: wire.format_key,
        format_label: wire.format_label,
        color_identity: wire.color_identity,
        commanders: wire.commanders.into_iter().map(|c| c.name).collect(),
        candidate_count: wire.candidate_count,
        scanned_count: wire.scanned_count,
        cards: wire
            .cards
            .into_iter()
            .map(|entry| SuggestionCardOut {
                card: CardLine {
                    id: entry.card.id,
                    name: entry.card.name,
                    set_code: entry.card.set_code,
                    collector_number: entry.card.collector_number,
                    type_line: entry.card.type_line,
                    mana_cost: entry.card.mana_cost,
                    usd: entry.card.prices.usd,
                    usd_foil: entry.card.prices.usd_foil,
                },
                edhrec_rank: entry.edhrec_rank,
                owned: entry.owned,
                roles: entry.roles,
            })
            .collect(),
        top: wire.top,
        roles: wire
            .roles
            .into_iter()
            .map(|role| SuggestionRoleOut {
                truncated: i64::try_from(role.card_ids.len()).unwrap_or(i64::MAX) < role.count,
                role: role.role,
                label: role.label,
                in_deck: role.in_deck,
                count: role.count,
                card_ids: role.card_ids,
            })
            .collect(),
        unclassified_count: wire.unclassified_count,
        caveats: wire.caveats,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_body_that_is_not_the_wire_shape_is_an_internal_failure() {
        let failure = project(b"{}").unwrap_err();
        assert!(
            !failure.0.contains("parse deck suggestions"),
            "{}",
            failure.0
        );
    }
}
