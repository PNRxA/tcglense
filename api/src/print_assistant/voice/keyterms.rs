//! The words the transcription should listen for: the names of the tokens the table's decks
//! make, and the helper slips'. Only for a clip spoken at a game — without one there is
//! nothing to bias towards, and key terms cost extra.

use std::collections::BTreeSet;

use crate::{
    error::AppError,
    handlers::decks::owned_deck_tokens,
    printers::slips::HelperSlip,
    ratelimit::{StricterClass, charge_user_class},
    state::AppState,
};

use super::super::seats::Seat;

/// Above 100 terms the service bills at least 20 seconds for a clip.
const MAX_TERMS: usize = 100;
/// The service's own bounds on one term.
const MAX_TERM_CHARS: usize = 50;
const MAX_TERM_WORDS: usize = 5;
/// Most decks read for one clip (a table has four players; a seat list may be longer).
const MAX_DECKS: usize = 6;

pub(super) async fn for_seats(
    state: &AppState,
    user_id: i32,
    game: &str,
    seats: &[Seat],
) -> Result<Vec<String>, AppError> {
    let decks: BTreeSet<i32> = seats.iter().filter_map(|seat| seat.deck_id).collect();
    let mut names: Vec<String> = HelperSlip::ALL
        .into_iter()
        .map(|helper| helper.name().to_string())
        .collect();
    for deck_id in decks.into_iter().take(MAX_DECKS) {
        // The deck page's token read, on its own budget. Used up, the clip is still heard,
        // with fewer words to listen for.
        if charge_user_class(state, StricterClass::Analytics, user_id)
            .await
            .is_err()
        {
            break;
        }
        match owned_deck_tokens(state, user_id, game, deck_id).await {
            Ok(made) => names.extend(made.tokens.into_iter().map(|token| token.name)),
            // Deleted between the two reads: it has no words to add.
            Err(AppError::NotFound(_)) => {}
            Err(err) => return Err(err),
        }
    }
    Ok(usable(names))
}

/// The names the service accepts as terms, each once, in the order given.
fn usable(names: Vec<String>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    names
        .iter()
        // A double-faced token is two names to say.
        .flat_map(|name| name.split("//"))
        .map(|name| {
            name.replace(['<', '>', '{', '}', '[', ']', '\\'], " ")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .filter(|name| {
            !name.is_empty()
                && name.chars().count() <= MAX_TERM_CHARS
                // The service splits a hyphenated word when it counts.
                && name.split([' ', '-', '/']).count() <= MAX_TERM_WORDS
        })
        .filter(|name| seen.insert(name.to_lowercase()))
        .take(MAX_TERMS)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terms_fit_the_services_rules() {
        let names = [
            "Treasure",
            "treasure",
            "Human // Zombie",
            "Kelp {T} [x]",
            "One Two Three Four Five Six",
            &"x".repeat(51),
            " ",
        ];
        assert_eq!(
            usable(names.map(str::to_string).to_vec()),
            ["Treasure", "Human", "Zombie", "Kelp T x"]
        );
        let many: Vec<String> = (0..500).map(|n| format!("Token{n}")).collect();
        assert_eq!(usable(many).len(), MAX_TERMS);
    }

    #[test]
    fn every_helper_slip_is_a_usable_term() {
        let names: Vec<String> = HelperSlip::ALL
            .into_iter()
            .map(|helper| helper.name().to_string())
            .collect();
        assert_eq!(usable(names).len(), HelperSlip::ALL.len());
    }
}
