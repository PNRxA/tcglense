//! `add_life_player` / `update_life_player` / `remove_life_player` / `reorder_life_players`:
//! change the seats of an active tracked game through the REST seat routes' cores
//! (`add_player_for`, `update_player_for`, `remove_player_for`, `reorder_players_for`).
//!
//! Every core loads the game through the owner-scoped `load_session` first (a foreign or unknown
//! game is the one not-found) and then the seat within it, and refuses a finished game (`409` →
//! `isError`). None of these tools writes a seat's life: a new seat starts on its starting life
//! (inside the core), and a wrong total is corrected with `change_life`, which records it in the
//! history. Rotation is never an argument — a new seat takes its layout position's, an edited
//! seat keeps its own.
//!
//! Write tools: `server.rs`'s dispatch refuses them for a read-only credential.
//! `update_life_player` and `remove_life_player` are destructive (overwrite / delete).

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;

use crate::handlers::tools::life::{
    LifeSeatResponse, MAX_PLAYERS, ReorderLifeSeatsRequest, UpdateLifeSeatRequest, add_player_for,
    get_session_for, remove_player_for, reorder_players_for, update_player_for,
};

use super::super::{ToolContext, ToolFailure, input_schema, resolve_game, write};
use super::start::StartPlayer;
use super::view::{self, LifeGameDetail};
use super::{PLAYER_CONFIRMATION, PLAYER_REMOVE_CONFIRMATION};

pub const ADD_NAME: &str = "add_life_player";
pub const UPDATE_NAME: &str = "update_life_player";
pub const REMOVE_NAME: &str = "remove_life_player";
pub const REORDER_NAME: &str = "reorder_life_players";

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct AddLifePlayerInput {
    /// The tracked game's `id` (from list_life_games). It must be active.
    pub game_id: i32,
    /// The new player — the same shape as one of start_life_game's players.
    #[serde(flatten)]
    pub player: StartPlayer,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct UpdateLifePlayerInput {
    /// The tracked game's `id` (from list_life_games). It must be active.
    pub game_id: i32,
    /// The player's `id`, from that game's players.
    pub player_id: i32,
    /// The player's new name. Absent = unchanged.
    #[serde(default)]
    #[schemars(length(min = 1, max = 60))]
    #[schemars(with = "String")]
    pub name: Option<String>,
    /// Link the player to this deck of the user's (its deck_id from list_decks), replacing any
    /// deck or commander they had. At most one of deck_id / commander_card_id / clear_link.
    #[serde(default)]
    #[schemars(with = "i32")]
    pub deck_id: Option<i32>,
    /// Link the player to this commander (a card `id` from search_cards), replacing any deck or
    /// commander they had.
    #[serde(default)]
    #[schemars(length(min = 1, max = 200))]
    #[schemars(with = "String")]
    pub commander_card_id: Option<String>,
    /// true to remove the player's deck or commander link.
    #[serde(default)]
    #[schemars(with = "bool")]
    pub clear_link: Option<bool>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct RemoveLifePlayerInput {
    /// The tracked game's `id` (from list_life_games). It must be active.
    pub game_id: i32,
    /// The player's `id`, from that game's players.
    pub player_id: i32,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct ReorderLifePlayersInput {
    /// The tracked game's `id` (from list_life_games). It must be active.
    pub game_id: i32,
    /// Every one of the game's player ids, each exactly once, in the new seat order.
    #[schemars(length(min = 1, max = 12))]
    pub player_ids: Vec<i32>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

pub fn add_tool() -> Tool {
    Tool::new(
        ADD_NAME,
        format!(
            "Add a player to an active tracked game (at most 12 players), seated after the last \
             one and starting on their own full life (starting_life, else the game's). \
             Optionally link one of the user's decks (its deck_id from list_decks) or the \
             commander they are playing (commander_card_id from search_cards) — not both. A \
             finished game cannot be changed. Returns the game with the new player's id. \
             {PLAYER_CONFIRMATION}"
        ),
        input_schema::<AddLifePlayerInput>(),
    )
    .with_title("Add a life-counter player")
    .with_annotations(write("Add a life-counter player", false))
}

pub fn update_tool() -> Tool {
    Tool::new(
        UPDATE_NAME,
        format!(
            "Rename a player in an active tracked game, or change which deck (deck_id from \
             list_decks) or commander (commander_card_id from search_cards) they are linked to \
             — a new link replaces the old one, clear_link: true removes it. Absent fields are \
             unchanged. This never changes life: correct a total with change_life. A finished \
             game cannot be changed. Returns the game. {PLAYER_CONFIRMATION}"
        ),
        input_schema::<UpdateLifePlayerInput>(),
    )
    .with_title("Edit a life-counter player")
    .with_annotations(write("Edit a life-counter player", true))
}

pub fn remove_tool() -> Tool {
    Tool::new(
        REMOVE_NAME,
        format!(
            "Remove a player from an active tracked game. Every change recorded for that \
             player is deleted with them and cannot be undone; commander damage they dealt to \
             others stays, from a player who has left. The last player cannot be removed — \
             delete the game instead. A finished game cannot be changed. Returns the game. \
             {PLAYER_REMOVE_CONFIRMATION}"
        ),
        input_schema::<RemoveLifePlayerInput>(),
    )
    .with_title("Remove a life-counter player")
    .with_annotations(write("Remove a life-counter player", true))
}

pub fn reorder_tool() -> Tool {
    Tool::new(
        REORDER_NAME,
        format!(
            "Set the seat order of an active tracked game: player_ids must be every one of the \
             game's player ids (from get_life_game), each exactly once, in the new order. Life \
             and history are unchanged. A finished game cannot be changed. Returns the game. \
             {PLAYER_CONFIRMATION}"
        ),
        input_schema::<ReorderLifePlayersInput>(),
    )
    .with_title("Reorder life-counter players")
    .with_annotations(write("Reorder life-counter players", false))
}

/// The link an edit asks for: `None` = keep the seat's, `Some((deck, commander))` = replace.
type Link = Option<(Option<i32>, Option<String>)>;

/// Shape checks that need no database: something to change, and at most one link instruction.
fn requested_link(input: &UpdateLifePlayerInput) -> Result<Link, ToolFailure> {
    let clear = input.clear_link.unwrap_or(false);
    let instructions = [
        input.deck_id.is_some(),
        input.commander_card_id.is_some(),
        clear,
    ];
    match instructions.iter().filter(|given| **given).count() {
        0 if input.name.is_none() => Err(ToolFailure::new(
            "give a name, a deck_id, a commander_card_id or clear_link: true",
        )),
        0 => Ok(None),
        1 => Ok(Some((input.deck_id, input.commander_card_id.clone()))),
        _ => Err(ToolFailure::new(
            "give at most one of deck_id, commander_card_id or clear_link: true — a player has \
             a deck or a commander, not both",
        )),
    }
}

/// The core's full-replace body, built from the seat as it stands and the edit: what the edit
/// leaves out is sent back unchanged — the rotation always, so the seat stays where it sits.
fn replace_body(
    seat: &LifeSeatResponse,
    name: Option<String>,
    link: Link,
) -> UpdateLifeSeatRequest {
    let (deck_id, commander_card_id) =
        link.unwrap_or_else(|| (seat.deck_id, seat.commander_card_id.clone()));
    UpdateLifeSeatRequest {
        name: name.unwrap_or_else(|| seat.name.clone()),
        deck_id,
        commander_card_id,
        rotation: seat.rotation,
    }
}

pub async fn add(
    ctx: &ToolContext<'_>,
    input: AddLifePlayerInput,
) -> Result<LifeGameDetail, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    if input.player.links_both() {
        return Err(ToolFailure::new(
            "a player has a deck or a commander, not both",
        ));
    }
    let detail = add_player_for(
        ctx.state,
        ctx.principal.user.id,
        &game,
        input.game_id,
        input.player.into_seat(),
    )
    .await?;
    Ok(view::detail(ctx.links, detail))
}

pub async fn update(
    ctx: &ToolContext<'_>,
    input: UpdateLifePlayerInput,
) -> Result<LifeGameDetail, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let link = requested_link(&input)?;
    let user_id = ctx.principal.user.id;
    // The REST body is a full replace, so the edit is merged onto the seat as it stands. The
    // read is the owner-scoped `load_session` (a foreign or unknown game is the one not-found).
    let current = get_session_for(ctx.state, user_id, &game, input.game_id).await?;
    let body = match current
        .session
        .players
        .iter()
        .find(|seat| seat.id == input.player_id)
    {
        Some(seat) => replace_body(seat, input.name, link),
        // Not one of this game's seats: let the core answer (a finished game's conflict, else
        // its "player not found"). The blank name means nothing could be written regardless.
        None => UpdateLifeSeatRequest {
            name: String::new(),
            deck_id: None,
            commander_card_id: None,
            rotation: 0,
        },
    };
    update_player_for(
        ctx.state,
        user_id,
        &game,
        input.game_id,
        input.player_id,
        body,
    )
    .await?;
    let detail = get_session_for(ctx.state, user_id, &game, input.game_id).await?;
    Ok(view::detail(ctx.links, detail))
}

pub async fn remove(
    ctx: &ToolContext<'_>,
    input: RemoveLifePlayerInput,
) -> Result<LifeGameDetail, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let detail = remove_player_for(
        ctx.state,
        ctx.principal.user.id,
        &game,
        input.game_id,
        input.player_id,
    )
    .await?;
    Ok(view::detail(ctx.links, detail))
}

pub async fn reorder(
    ctx: &ToolContext<'_>,
    input: ReorderLifePlayersInput,
) -> Result<LifeGameDetail, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    if input.player_ids.is_empty() || input.player_ids.len() > MAX_PLAYERS {
        return Err(ToolFailure::new(format!(
            "player_ids must list the game's players (1–{MAX_PLAYERS}), each once"
        )));
    }
    let detail = reorder_players_for(
        ctx.state,
        ctx.principal.user.id,
        &game,
        input.game_id,
        ReorderLifeSeatsRequest {
            player_ids: input.player_ids,
        },
    )
    .await?;
    Ok(view::detail(ctx.links, detail))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(
        name: Option<&str>,
        deck_id: Option<i32>,
        commander_card_id: Option<&str>,
        clear_link: Option<bool>,
    ) -> UpdateLifePlayerInput {
        UpdateLifePlayerInput {
            game_id: 1,
            player_id: 2,
            name: name.map(str::to_string),
            deck_id,
            commander_card_id: commander_card_id.map(str::to_string),
            clear_link,
            game: None,
        }
    }

    fn seat() -> LifeSeatResponse {
        LifeSeatResponse {
            id: 2,
            position: 1,
            name: "Sam".into(),
            deck_id: None,
            deck_name: None,
            commander_card_id: Some("cmd".into()),
            commander_name: Some("Krenko".into()),
            starting_life: 40,
            life: 31,
            rotation: 180,
            result: "none".into(),
        }
    }

    #[test]
    fn an_edit_gives_something_and_at_most_one_link_instruction() {
        assert!(requested_link(&edit(None, None, None, None)).is_err());
        assert!(requested_link(&edit(None, None, None, Some(false))).is_err());
        assert_eq!(
            requested_link(&edit(Some("Al"), None, None, None)).unwrap(),
            None
        );
        assert_eq!(
            requested_link(&edit(None, Some(4), None, None)).unwrap(),
            Some((Some(4), None))
        );
        assert_eq!(
            requested_link(&edit(None, None, Some("abc"), None)).unwrap(),
            Some((None, Some("abc".into())))
        );
        assert_eq!(
            requested_link(&edit(None, None, None, Some(true))).unwrap(),
            Some((None, None))
        );
        assert!(requested_link(&edit(None, Some(4), Some("abc"), None)).is_err());
        assert!(requested_link(&edit(None, Some(4), None, Some(true))).is_err());
        assert!(requested_link(&edit(None, None, Some("abc"), Some(true))).is_err());
    }

    #[test]
    fn the_replace_body_keeps_what_the_edit_leaves_out_and_the_rotation_always() {
        let renamed = replace_body(&seat(), Some("Samantha".into()), None);
        assert_eq!(renamed.name, "Samantha");
        assert_eq!(renamed.deck_id, None);
        assert_eq!(renamed.commander_card_id.as_deref(), Some("cmd"));
        assert_eq!(renamed.rotation, 180);

        let relinked = replace_body(&seat(), None, Some((Some(9), None)));
        assert_eq!(relinked.name, "Sam");
        assert_eq!(relinked.deck_id, Some(9));
        assert_eq!(
            relinked.commander_card_id, None,
            "a new link replaces the old"
        );
        assert_eq!(relinked.rotation, 180);

        let cleared = replace_body(&seat(), None, Some((None, None)));
        assert_eq!((cleared.deck_id, cleared.commander_card_id), (None, None));
    }
}
