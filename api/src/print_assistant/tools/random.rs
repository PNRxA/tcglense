//! `pick_random_cards`: a uniform draw over the **distinct cards** a filter matches. The
//! server draws (`PlayRng`, seeded from the operating system): a language model asked to
//! choose at random returns its favourites. A card with thirty printings is as likely as one
//! with a single printing, and no card is drawn twice.

use std::collections::BTreeMap;

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use sea_orm::{ColumnTrait, Order, QueryFilter, QueryOrder, QuerySelect, sea_query::NullOrdering};
use serde::{Deserialize, Serialize};

use crate::{
    entities::card,
    error::AppError,
    handlers::{catalog::CardFilter, decks::identity_key},
    mcp::tools::{
        MAX_SEARCH_SYNTAX_CHARS, ToolFailure, check_len, check_range, input_schema, read_only,
        trimmed,
    },
    play::rng::PlayRng,
    scryfall::search::bare_name_terms,
    state::AppState,
};

pub(super) const NAME: &str = "pick_random_cards";
const MAX_COUNT: u8 = 5;

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub(super) struct Input {
    /// search_cards' filter syntax, with a key on every term: `t:token t:human`,
    /// `t:goblin -t:token`, `t:token c:g pow>=4`. A bare word is refused: it would match names.
    #[schemars(length(min = 1, max = MAX_SEARCH_SYNTAX_CHARS))]
    filter: String,
    /// How many different cards; default 1.
    #[serde(default)]
    #[schemars(with = "u8", range(min = 1, max = MAX_COUNT))]
    count: Option<u8>,
}

#[derive(Debug, Serialize)]
pub(super) struct Output {
    /// Fewer than asked for when the filter matches fewer.
    pub(super) cards: Vec<Picked>,
    /// How many different cards the draw was from.
    pub(super) drawn_from: usize,
}

#[derive(Debug, Serialize)]
pub(super) struct Picked {
    pub(super) card_id: String,
    pub(super) name: String,
    type_line: Option<String>,
    set_code: String,
    collector_number: String,
    power: Option<String>,
    toughness: Option<String>,
}

pub(super) fn tool() -> Tool {
    Tool::new(
        NAME,
        "Draw different cards at random, each equally likely, from every card a filter matches. \
         The only way to answer a request for something random.",
        input_schema::<Input>(),
    )
    .with_annotations(read_only("Pick random cards"))
}

pub(super) async fn run(state: &AppState, game: &str, input: Input) -> Result<Output, ToolFailure> {
    let count = usize::from(check_range("count", input.count.unwrap_or(1), MAX_COUNT)?);
    let filter =
        trimmed(Some(&input.filter)).ok_or_else(|| ToolFailure::new("filter can't be empty"))?;
    check_len("filter", filter, MAX_SEARCH_SYNTAX_CHARS)?;
    let bare = bare_name_terms(filter).map_err(AppError::from)?;
    if let Some(word) = bare.first() {
        return Err(ToolFailure::new(format!(
            "`{word}` alone would match card names, not a kind of card. Give every term a key: \
             a type is `t:{word}`, a card's name `name:{word}`."
        )));
    }
    let matching = CardFilter::parse(game, filter, state.dialect())?.printings(game);
    let rows: Vec<(Option<String>, String)> = matching
        .clone()
        .select_only()
        .column(card::Column::OracleId)
        .column(card::Column::Name)
        .distinct()
        .into_tuple()
        .all(&state.db)
        .await
        .map_err(AppError::from)?;
    // One entry per card, in a stable order: the draw alone decides.
    let pool: BTreeMap<String, (Option<String>, String)> = rows
        .into_iter()
        .map(|(oracle_id, name)| (identity_key(oracle_id.as_deref(), &name), (oracle_id, name)))
        .collect();
    let drawn_from = pool.len();
    let picks = PlayRng::from_entropy().sample(drawn_from, count);
    let mut identities: Vec<Option<(Option<String>, String)>> =
        pool.into_values().map(Some).collect();
    let mut cards = Vec::with_capacity(picks.len());
    for pick in picks {
        let Some((oracle_id, name)) = identities.get_mut(pick).and_then(Option::take) else {
            continue;
        };
        let of_card = match oracle_id.filter(|id| !id.is_empty()) {
            Some(oracle_id) => card::Column::OracleId.eq(oracle_id),
            None => card::Column::Name.eq(name),
        };
        // The newest printing the filter itself matched (a named set stays that set).
        let printing = matching
            .clone()
            .filter(of_card)
            .order_by_with_nulls(card::Column::ReleasedAt, Order::Desc, NullOrdering::Last)
            .order_by_desc(card::Column::Id)
            .one(&state.db)
            .await
            .map_err(AppError::from)?;
        cards.extend(printing.map(|card| Picked {
            card_id: card.external_id,
            name: card.name,
            type_line: card.type_line,
            set_code: card.set_code,
            collector_number: card.collector_number,
            power: card.power,
            toughness: card.toughness,
        }));
    }
    Ok(Output { cards, drawn_from })
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use sea_orm::{ActiveModelTrait, IntoActiveModel};

    use super::*;
    use crate::{print_assistant::tests::state_over, test_support::card_model};

    /// Three Humans — one with many printings — a card only *named* human, and a Zombie.
    async fn pool() -> AppState {
        let state = state_over(crate::test_support::migrated_memory_db().await, None);
        let mut id = 0;
        let mut add = |name: &str, oracle: Option<&str>, type_line: &str, printings: i32| {
            (0..printings)
                .map(|n| {
                    id += 1;
                    let mut card = card_model(id);
                    card.name = name.to_string();
                    card.oracle_id = oracle.map(str::to_string);
                    card.type_line = Some(type_line.to_string());
                    card.released_at = Some(format!("20{:02}-01-01", 10 + n));
                    card
                })
                .collect::<Vec<_>>()
        };
        let cards = [
            add("Human", Some("o-human"), "Token Creature — Human", 30),
            add(
                "Human Soldier",
                Some("o-soldier"),
                "Token Creature — Human Soldier",
                1,
            ),
            add("Citizen", None, "Token Creature — Human Citizen", 2),
            add("Human Frailty", Some("o-frailty"), "Instant", 1),
            add("Zombie", Some("o-zombie"), "Token Creature — Zombie", 1),
        ];
        for card in cards.into_iter().flatten() {
            card.into_active_model().insert(&state.db).await.unwrap();
        }
        state
    }

    fn input(filter: &str, count: u8) -> Input {
        Input {
            filter: filter.to_string(),
            count: Some(count),
        }
    }

    #[tokio::test]
    async fn the_draw_is_over_different_cards_not_printings() {
        let state = pool().await;
        for _ in 0..20 {
            let out = run(&state, "mtg", input("t:token t:human", 3))
                .await
                .unwrap();
            assert_eq!(out.drawn_from, 3, "33 printings, three cards");
            let names: HashSet<&str> = out.cards.iter().map(|c| c.name.as_str()).collect();
            assert_eq!(names, HashSet::from(["Human", "Human Soldier", "Citizen"]));
        }
        // Asking for more than there are gives each once.
        let out = run(&state, "mtg", input("t:token t:human", 5))
            .await
            .unwrap();
        assert_eq!(out.cards.len(), 3);
        // One card's chance doesn't grow with its printings: 30 of the 33 are "Human".
        let mut humans = 0;
        for _ in 0..120 {
            let out = run(&state, "mtg", input("t:token t:human", 1))
                .await
                .unwrap();
            humans += usize::from(out.cards[0].name == "Human");
        }
        assert!((15..=70).contains(&humans), "{humans} of 120");
    }

    #[tokio::test]
    async fn the_newest_matching_printing_stands_for_the_card() {
        let state = pool().await;
        let out = run(&state, "mtg", input("t:human name:/^human$/", 1))
            .await
            .unwrap();
        assert_eq!(out.cards[0].card_id, "ext-30");
    }

    #[tokio::test]
    async fn a_bare_word_is_refused_with_the_way_to_say_it() {
        let state = pool().await;
        for filter in [
            "human",
            "t:token human",
            "-human t:token",
            "t:token \"human\"",
        ] {
            let ToolFailure(message) = run(&state, "mtg", input(filter, 1)).await.unwrap_err();
            assert!(message.contains("t:human"), "{message}");
        }
        assert!(run(&state, "mtg", input("  ", 1)).await.is_err());
        assert!(run(&state, "mtg", input("t:human", 6)).await.is_err());
        let none = run(&state, "mtg", input("t:dragon", 2)).await.unwrap();
        assert!(none.cards.is_empty() && none.drawn_from == 0);
    }
}
