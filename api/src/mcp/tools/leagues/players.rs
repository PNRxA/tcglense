//! `add_league_player` / `update_league_player` / `remove_league_player`: a league's roster
//! through `add_league_player_for`, `update_league_player_for` and `remove_league_player_for`
//! (the REST `POST` / `PATCH` / `DELETE …/players` cores). A player is addressed by its roster
//! `id` (`get_league`), as the life tools address a seat; a default deck by its `deck_id` from
//! `list_decks` — the key the deck seal reads.
//!
//! Every core locks the league first and then loads the player within it, so a foreign league
//! or another league's player is the one not-found; a finished league is the core's 409.
//! `update_league_player` is a patch: absent fields are unchanged, and a new deck replaces a
//! commander (and vice versa) exactly as the REST `PATCH` does.
//!
//! Write tools: `server.rs`'s dispatch refuses them for a read-only credential.
//! `update_league_player` and `remove_league_player` are destructive.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;

use crate::handlers::tools::leagues::{
    AddLeaguePlayerRequest, Patch, UpdateLeaguePlayerRequest, add_league_player_for,
    remove_league_player_for, update_league_player_for,
};

use super::super::{ToolContext, ToolFailure, input_schema, resolve_game, write};
use super::LEAGUE_PLAYER_CONFIRMATION;
use super::view::{self, LeagueView};

pub const ADD_NAME: &str = "add_league_player";
pub const UPDATE_NAME: &str = "update_league_player";
pub const REMOVE_NAME: &str = "remove_league_player";

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct AddLeaguePlayerInput {
    pub league_id: i32,
    #[schemars(length(min = 1, max = 60))]
    pub name: String,
    /// Their default deck, from list_decks; not with commander_card_id.
    #[serde(default)]
    #[schemars(with = "i32")]
    pub deck_id: Option<i32>,
    /// A card `id`: the commander they play, when the user doesn't have the deck.
    #[serde(default)]
    #[schemars(length(min = 1, max = 200))]
    #[schemars(with = "String")]
    pub commander_card_id: Option<String>,
    /// Default "mtg", the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct UpdateLeaguePlayerInput {
    pub league_id: i32,
    pub player_id: i32,
    #[serde(default)]
    #[schemars(length(min = 1, max = 60))]
    #[schemars(with = "String")]
    pub name: Option<String>,
    #[serde(default)]
    #[schemars(with = "i32")]
    pub deck_id: Option<i32>,
    #[serde(default)]
    #[schemars(length(min = 1, max = 200))]
    #[schemars(with = "String")]
    pub commander_card_id: Option<String>,
    #[serde(default)]
    #[schemars(with = "bool")]
    pub clear_link: Option<bool>,
    /// true: skipped when rounds are drawn, record kept; false reinstates.
    #[serde(default)]
    #[schemars(with = "bool")]
    pub dropped: Option<bool>,
    /// Default "mtg", the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct RemoveLeaguePlayerInput {
    pub league_id: i32,
    pub player_id: i32,
    /// Default "mtg", the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

pub fn add_tool() -> Tool {
    Tool::new(
        ADD_NAME,
        format!(
            "Add a player to a league's roster (at most 64; names unique ignoring case), \
             optionally with a default deck (deck_id from list_decks) or commander \
             (commander_card_id), not both — what a started table seats them with. \
             {LEAGUE_PLAYER_CONFIRMATION}"
        ),
        input_schema::<AddLeaguePlayerInput>(),
    )
    .with_title("Add a league player")
    .with_annotations(write("Add a league player", false))
}

pub fn update_tool() -> Tool {
    Tool::new(
        UPDATE_NAME,
        format!(
            "Rename a league player, drop or reinstate them, or relink their default: a deck \
             (deck_id from list_decks) or a commander (commander_card_id) replaces it, \
             clear_link: true removes it — at most one of the three. Absent fields are \
             unchanged; games already played keep their names. {LEAGUE_PLAYER_CONFIRMATION}"
        ),
        input_schema::<UpdateLeaguePlayerInput>(),
    )
    .with_title("Edit a league player")
    .with_annotations(write("Edit a league player", true))
}

pub fn remove_tool() -> Tool {
    Tool::new(
        REMOVE_NAME,
        format!(
            "Remove a player from a league's roster — only one never seated at a table (a bye \
             included); drop one who has played instead (update_league_player). \
             {LEAGUE_PLAYER_CONFIRMATION}"
        ),
        input_schema::<RemoveLeaguePlayerInput>(),
    )
    .with_title("Remove a league player")
    .with_annotations(write("Remove a league player", true))
}

/// Refuse a player naming both a deck and a commander — before anything is read (the core's
/// `require_single_link` would answer the same, after the lookups).
fn check_add(input: &AddLeaguePlayerInput) -> Result<(), ToolFailure> {
    if input.deck_id.is_some() && input.commander_card_id.is_some() {
        return Err(ToolFailure::new(
            "a player has a default deck or a commander, not both",
        ));
    }
    Ok(())
}

/// The core's patch: at least one change, and at most one of the three link changes.
fn update_request(
    input: UpdateLeaguePlayerInput,
) -> Result<UpdateLeaguePlayerRequest, ToolFailure> {
    let clear = input.clear_link == Some(true);
    let links = usize::from(input.deck_id.is_some())
        + usize::from(input.commander_card_id.is_some())
        + usize::from(clear);
    if links > 1 {
        return Err(ToolFailure::new(
            "give at most one of deck_id, commander_card_id and clear_link",
        ));
    }
    if links == 0 && input.name.is_none() && input.dropped.is_none() {
        return Err(ToolFailure::new(
            "give at least one change: name, deck_id, commander_card_id, clear_link or dropped",
        ));
    }
    let (deck_id, commander_card_id) = if clear {
        (Patch::Null, Patch::Null)
    } else {
        (
            input.deck_id.map_or(Patch::Absent, Patch::Value),
            input.commander_card_id.map_or(Patch::Absent, Patch::Value),
        )
    };
    Ok(UpdateLeaguePlayerRequest {
        name: input.name,
        deck_id,
        commander_card_id,
        dropped: input.dropped,
    })
}

pub async fn add(
    ctx: &ToolContext<'_>,
    input: AddLeaguePlayerInput,
) -> Result<LeagueView, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    check_add(&input)?;
    let request = AddLeaguePlayerRequest {
        name: input.name,
        deck_id: input.deck_id,
        commander_card_id: input.commander_card_id,
    };
    let detail = add_league_player_for(
        ctx.state,
        ctx.principal.user.id,
        &game,
        input.league_id,
        request,
    )
    .await?;
    Ok(view::league(ctx.links, detail, None, 1))
}

pub async fn update(
    ctx: &ToolContext<'_>,
    input: UpdateLeaguePlayerInput,
) -> Result<LeagueView, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let (league_id, player_id) = (input.league_id, input.player_id);
    let request = update_request(input)?;
    let detail = update_league_player_for(
        ctx.state,
        ctx.principal.user.id,
        &game,
        league_id,
        player_id,
        request,
    )
    .await?;
    Ok(view::league(ctx.links, detail, None, 1))
}

pub async fn remove(
    ctx: &ToolContext<'_>,
    input: RemoveLeaguePlayerInput,
) -> Result<LeagueView, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let detail = remove_league_player_for(
        ctx.state,
        ctx.principal.user.id,
        &game,
        input.league_id,
        input.player_id,
    )
    .await?;
    Ok(view::league(ctx.links, detail, None, 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> UpdateLeaguePlayerInput {
        UpdateLeaguePlayerInput {
            league_id: 1,
            player_id: 2,
            name: None,
            deck_id: None,
            commander_card_id: None,
            clear_link: None,
            dropped: None,
            game: None,
        }
    }

    #[test]
    fn an_update_is_a_patch_with_at_most_one_link_change() {
        assert!(update_request(input()).is_err(), "nothing to change");
        let both = UpdateLeaguePlayerInput {
            deck_id: Some(3),
            clear_link: Some(true),
            ..input()
        };
        assert!(update_request(both).is_err());

        let deck = update_request(UpdateLeaguePlayerInput {
            deck_id: Some(3),
            ..input()
        })
        .unwrap();
        assert_eq!(deck.deck_id, Patch::Value(3));
        assert_eq!(deck.commander_card_id, Patch::Absent, "the core clears it");

        let cleared = update_request(UpdateLeaguePlayerInput {
            clear_link: Some(true),
            ..input()
        })
        .unwrap();
        assert_eq!(cleared.deck_id, Patch::Null);
        assert_eq!(cleared.commander_card_id, Patch::Null);

        let dropped = update_request(UpdateLeaguePlayerInput {
            dropped: Some(true),
            ..input()
        })
        .unwrap();
        assert_eq!(dropped.dropped, Some(true));
        assert_eq!(dropped.deck_id, Patch::Absent);
        // clear_link: false is no change at all.
        assert!(
            update_request(UpdateLeaguePlayerInput {
                clear_link: Some(false),
                ..input()
            })
            .is_err()
        );
    }

    #[test]
    fn a_new_player_links_a_deck_or_a_commander_not_both() {
        let player = |deck: Option<i32>, commander: Option<&str>| AddLeaguePlayerInput {
            league_id: 1,
            name: "Ann".to_string(),
            deck_id: deck,
            commander_card_id: commander.map(str::to_string),
            game: None,
        };
        assert!(check_add(&player(Some(1), Some("abc"))).is_err());
        assert!(check_add(&player(Some(1), None)).is_ok());
        assert!(check_add(&player(None, Some("abc"))).is_ok());
        assert!(check_add(&player(None, None)).is_ok());
    }
}
