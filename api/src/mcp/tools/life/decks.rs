//! `deck_name` resolution for `start_life_game`: MCP has no deck-listing tool (a grant for it
//! would read deck contents), so a seat can name one of the caller's decks by name and this
//! picks it — case-insensitive exact name first, else a unique every-word substring match
//! (the shared `every_word_matches` seam). No match, or more than one, is a tool failure
//! naming up to [`MAX_CANDIDATES`] candidates (id + name) so the assistant can ask the user.
//!
//! Every query is scoped to the caller's decks for the game, SeaORM-only and bounded.

use sea_orm::sea_query::{Expr, Func};
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect};

use crate::entities::{deck, prelude::Deck};
use crate::error::AppError;
use crate::handlers::shared::search::every_word_matches;

use super::super::ToolFailure;

/// Most candidate decks a failure names.
pub const MAX_CANDIDATES: usize = 10;
/// Longest `deck_name` accepted (a deck's own name is at most 200 characters).
pub const MAX_DECK_NAME: usize = 200;

/// A deck the caller owns: `(id, name)`.
type DeckRef = (i32, String);

/// The caller's decks for `game` matching `condition`, most recently updated first, at most
/// `limit`.
async fn own_decks<C: ConnectionTrait>(
    db: &C,
    user_id: i32,
    game: &str,
    condition: Option<sea_orm::Condition>,
    limit: u64,
) -> Result<Vec<DeckRef>, AppError> {
    let mut query = Deck::find()
        .select_only()
        .column(deck::Column::Id)
        .column(deck::Column::Name)
        .filter(deck::Column::UserId.eq(user_id))
        .filter(deck::Column::Game.eq(game));
    if let Some(condition) = condition {
        query = query.filter(condition);
    }
    Ok(query
        .order_by_desc(deck::Column::UpdatedAt)
        .order_by_desc(deck::Column::Id)
        .limit(limit)
        .into_tuple()
        .all(db)
        .await?)
}

/// `id "name"` for each candidate, comma-separated, with a marker when there are more.
fn describe(candidates: &[DeckRef]) -> String {
    let mut listed: Vec<String> = candidates
        .iter()
        .take(MAX_CANDIDATES)
        .map(|(id, name)| format!("{id} \"{name}\""))
        .collect();
    if candidates.len() > MAX_CANDIDATES {
        listed.push("and more".to_string());
    }
    listed.join(", ")
}

/// Resolve `name` to one of the caller's decks for `game`, returning its id.
pub async fn resolve_deck_name<C: ConnectionTrait>(
    db: &C,
    user_id: i32,
    game: &str,
    name: &str,
) -> Result<i32, ToolFailure> {
    let name = name.trim();
    if name.is_empty() {
        return Err(ToolFailure::new("deck_name must not be blank"));
    }
    if name.chars().count() > MAX_DECK_NAME {
        return Err(ToolFailure::new(format!(
            "deck_name must be at most {MAX_DECK_NAME} characters"
        )));
    }
    let over = (MAX_CANDIDATES + 1) as u64;

    // 1. The exact name, ignoring case. Lower-cased the way `every_word_matches` folds (ASCII,
    //    matching SQLite's `LOWER()`), so both steps agree on what "the same name" means.
    let exact =
        Expr::expr(Func::lower(Expr::col(deck::Column::Name))).eq(name.to_ascii_lowercase());
    let exact = sea_orm::Condition::all().add(exact);
    let matches = own_decks(db, user_id, game, Some(exact), over).await?;
    match matches.as_slice() {
        [(id, _)] => return Ok(*id),
        [] => {}
        _ => {
            return Err(ToolFailure::new(format!(
                "several of the user's decks are named \"{name}\": {}. Ask the user which one, \
                 then pass its deck_id.",
                describe(&matches)
            )));
        }
    }

    // 2. Every word of `name` in the deck's name.
    let words = every_word_matches(deck::Column::Name, name)?;
    let matches = own_decks(db, user_id, game, Some(words), over).await?;
    match matches.as_slice() {
        [(id, _)] => Ok(*id),
        [] => {
            let recent = own_decks(db, user_id, game, None, over).await?;
            if recent.is_empty() {
                return Err(ToolFailure::new(format!(
                    "no deck matches \"{name}\": the user has no decks for this game. Name the \
                     seat without a deck, or use commander_card_id."
                )));
            }
            Err(ToolFailure::new(format!(
                "no deck matches \"{name}\". The user's most recent decks: {}. Ask the user \
                 which one they meant, then pass its deck_id.",
                describe(&recent)
            )))
        }
        _ => Err(ToolFailure::new(format!(
            "\"{name}\" matches several of the user's decks: {}. Ask the user which one, then \
             pass its deck_id.",
            describe(&matches)
        ))),
    }
}

#[cfg(test)]
mod tests {
    use chrono::Utc;
    use sea_orm::{ActiveModelTrait, DatabaseConnection, Set};

    use super::*;
    use crate::test_support::{insert_user, migrated_memory_db};

    async fn deck(db: &DatabaseConnection, user_id: i32, game: &str, name: &str) -> i32 {
        let now = Utc::now();
        deck::ActiveModel {
            user_id: Set(user_id),
            game: Set(game.to_string()),
            folder_id: Set(None),
            name: Set(name.to_string()),
            description: Set(None),
            format: Set(None),
            is_public: Set(false),
            created_at: Set(now),
            updated_at: Set(now),
            ..Default::default()
        }
        .insert(db)
        .await
        .expect("insert deck")
        .id
    }

    #[tokio::test]
    async fn an_exact_name_wins_then_a_unique_substring_and_otherwise_candidates_are_named() {
        let db = migrated_memory_db().await;
        let me = insert_user(&db, "me@example.test").await;
        let other = insert_user(&db, "other@example.test").await;
        let atraxa = deck(&db, me, "mtg", "Atraxa").await;
        let atraxa_superfriends = deck(&db, me, "mtg", "Atraxa Superfriends").await;
        let krenko = deck(&db, me, "mtg", "Krenko Goblins").await;
        let _theirs = deck(&db, other, "mtg", "Yuriko Ninjas").await;

        // Exact (case-insensitive) beats the longer name that also contains it.
        assert_eq!(
            resolve_deck_name(&db, me, "mtg", " atraxa ").await.unwrap(),
            atraxa
        );
        // A unique every-word substring match, words in any order.
        assert_eq!(
            resolve_deck_name(&db, me, "mtg", "goblins krenko")
                .await
                .unwrap(),
            krenko
        );
        assert_eq!(
            resolve_deck_name(&db, me, "mtg", "superfriends")
                .await
                .unwrap(),
            atraxa_superfriends
        );

        // Ambiguous: several substring matches, each named with its id.
        let ToolFailure(message) = resolve_deck_name(&db, me, "mtg", "a").await.unwrap_err();
        assert!(message.contains("several"), "{message}");
        assert!(
            message.contains(&format!("{atraxa} \"Atraxa\"")),
            "{message}"
        );

        // No match: the user's own recent decks are offered — never another user's.
        let ToolFailure(message) = resolve_deck_name(&db, me, "mtg", "yuriko")
            .await
            .unwrap_err();
        assert!(message.contains("no deck matches"), "{message}");
        assert!(message.contains("Krenko Goblins"), "{message}");
        assert!(!message.contains("Yuriko"), "{message}");

        // Another user's deck never resolves, and a user with no decks is told so.
        let ToolFailure(message) = resolve_deck_name(&db, other, "mtg", "atraxa")
            .await
            .unwrap_err();
        assert!(message.contains("Yuriko Ninjas"), "{message}");
        let nobody = insert_user(&db, "nobody@example.test").await;
        let ToolFailure(message) = resolve_deck_name(&db, nobody, "mtg", "atraxa")
            .await
            .unwrap_err();
        assert!(message.contains("no decks"), "{message}");

        // Blank and oversized names are refused before any query.
        assert!(resolve_deck_name(&db, me, "mtg", "  ").await.is_err());
        let long = "x".repeat(MAX_DECK_NAME + 1);
        assert!(resolve_deck_name(&db, me, "mtg", &long).await.is_err());
    }

    #[tokio::test]
    async fn two_decks_with_the_same_name_are_ambiguous_and_candidates_are_capped() {
        let db = migrated_memory_db().await;
        let me = insert_user(&db, "me@example.test").await;
        deck(&db, me, "mtg", "Elves").await;
        deck(&db, me, "mtg", "ELVES").await;
        let ToolFailure(message) = resolve_deck_name(&db, me, "mtg", "elves")
            .await
            .unwrap_err();
        assert!(
            message.contains("several of the user's decks are named"),
            "{message}"
        );

        for i in 0..12 {
            deck(&db, me, "mtg", &format!("Burn {i}")).await;
        }
        let ToolFailure(message) = resolve_deck_name(&db, me, "mtg", "burn").await.unwrap_err();
        assert_eq!(
            message.matches("\"Burn ").count(),
            MAX_CANDIDATES,
            "{message}"
        );
        assert!(message.contains("and more"), "{message}");
    }
}
