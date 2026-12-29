//! One card as the assistant's own lookups answer it: what tells two tokens of one name apart
//! (a dozen are called just "Bird"), which the MCP server's shared card rows leave out.

use serde::Serialize;

use crate::{handlers::shared::CardResponse, mcp::dto::truncate_chars};

const MAX_TEXT_CHARS: usize = 200;

#[derive(Debug, Serialize)]
pub(super) struct CardRow {
    pub(super) card_id: String,
    pub(super) name: String,
    type_line: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    power: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    toughness: Option<String>,
    colors: Vec<String>,
    /// Rules text, shortened; each face's, with its size, for a card with several.
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    set_code: String,
    collector_number: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    no_image: bool,
}

impl From<CardResponse> for CardRow {
    fn from(card: CardResponse) -> Self {
        let text = card.oracle_text.or_else(|| {
            let faces: Vec<String> = card
                .faces
                .iter()
                .map(|face| {
                    let name = face.name.as_deref().unwrap_or_default();
                    let text = face.oracle_text.as_deref().unwrap_or_default();
                    match (&face.power, &face.toughness) {
                        (Some(power), Some(toughness)) => {
                            format!("{name} {power}/{toughness}: {text}")
                        }
                        _ => format!("{name}: {text}"),
                    }
                })
                .collect();
            (!faces.is_empty()).then(|| faces.join(" // "))
        });
        Self {
            card_id: card.id,
            name: card.name,
            type_line: card.type_line,
            power: card.power,
            toughness: card.toughness,
            colors: card.colors,
            text: text.map(|text| truncate_chars(&text, MAX_TEXT_CHARS)),
            set_code: card.set_code,
            collector_number: card.collector_number,
            no_image: !card.has_image,
        }
    }
}
