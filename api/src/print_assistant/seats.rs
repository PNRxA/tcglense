//! The life-counter game a request is made from: who sits where, with which deck.

use serde::Serialize;

use crate::{
    error::AppError,
    handlers::tools::life::{SeatRefs, load_session, seats_of, session_response},
    state::AppState,
};

/// One seat, as the model reads it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(super) struct Seat {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deck_id: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deck_name: Option<String>,
    /// A seat played from a commander alone (it has no deck).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commander_card_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commander_name: Option<String>,
}

/// The seats of `user_id`'s session, in table order. Foreign or unknown = `404`.
pub(super) async fn load(
    state: &AppState,
    user_id: i32,
    game: &str,
    session_id: i32,
) -> Result<Vec<Seat>, AppError> {
    let session = load_session(state, user_id, game, session_id).await?;
    let seats = seats_of(&state.db, session.id).await?;
    let refs = SeatRefs::resolve(&state.db, user_id, game, &seats).await?;
    Ok(session_response(&session, seats, &refs)
        .players
        .into_iter()
        .map(|seat| Seat {
            name: seat.name,
            // A link whose deck is gone resolves to no name: leave it out.
            deck_id: seat.deck_id.filter(|_| seat.deck_name.is_some()),
            deck_name: seat.deck_name,
            commander_card_id: seat.commander_card_id,
            commander_name: seat.commander_name,
        })
        .collect())
}
