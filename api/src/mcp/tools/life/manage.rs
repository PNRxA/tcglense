//! `update_life_game` / `delete_life_game`: edit a tracked game's settings through
//! `update_session_for` (the REST `PUT …/sessions/{id}` core) and delete one through
//! `delete_session_for` (`DELETE …/sessions/{id}`).
//!
//! Both work on a finished game too, exactly as the REST routes do: relabelling a game or
//! choosing which counters it shows is not rewriting its result, and deleting is the documented
//! way to take back a wrong one. The layout is never an argument (seat placement is the SPA's).
//!
//! Write tools: `server.rs`'s dispatch refuses them for a read-only credential. Both are
//! destructive — the edit overwrites stored values, the delete removes the game.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::tools::life::{
    STATUS_FINISHED, UpdateLifeSessionRequest, delete_session_for, get_session_for,
    update_session_for,
};

use super::super::{ToolContext, ToolFailure, input_schema, resolve_game, write};
use super::start::TrackedCounter;
use super::view::{self, LifeGameDetail};
use super::{GAME_DELETE_CONFIRMATION, GAME_EDIT_CONFIRMATION};

pub const UPDATE_NAME: &str = "update_life_game";
pub const DELETE_NAME: &str = "delete_life_game";

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct UpdateLifeGameInput {
    /// The game's `id`.
    pub game_id: i32,
    /// "" clears it.
    #[serde(default)]
    #[schemars(length(max = 200))]
    #[schemars(with = "String")]
    pub name: Option<String>,
    /// "" clears it; changing it leaves `counters` as they are.
    #[serde(default)]
    #[schemars(length(max = 50))]
    #[schemars(with = "String")]
    pub format: Option<String>,
    /// Replaces the whole set; [] turns all off (recorded values are kept).
    #[serde(default)]
    #[schemars(with = "Vec<TrackedCounter>")]
    pub counters: Option<Vec<TrackedCounter>>,
    /// Default "mtg", the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct DeleteLifeGameInput {
    /// The game's `id`.
    pub game_id: i32,
    /// Default "mtg", the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

/// What `delete_life_game` answers: the game that no longer exists, as it stood.
#[derive(Debug, Serialize)]
pub struct DeletedLifeGame {
    pub deleted: bool,
    pub game_id: i32,
    pub name: Option<String>,
    pub format: Option<String>,
    /// `active` or `finished`, as it was.
    pub status: String,
    /// The players' names, in seat order.
    pub players: Vec<String>,
    /// Whether the game was finished with a deck seated — its result no longer counts towards
    /// those decks' records.
    pub deck_records_changed: bool,
}

pub fn update_tool() -> Tool {
    Tool::new(
        UPDATE_NAME,
        format!(
            "Edit a tracked game's name, format or tracked counters — active or finished (its \
             result and history stay untouched). Give at least one; absent fields are \
             unchanged. Never changes life or seats (change_life; the player tools). \
             {GAME_EDIT_CONFIRMATION}"
        ),
        input_schema::<UpdateLifeGameInput>(),
    )
    .with_title("Edit a life-counter game")
    .with_annotations(write("Edit a life-counter game", true))
}

pub fn delete_tool() -> Tool {
    Tool::new(
        DELETE_NAME,
        format!(
            "Delete a tracked game, active or finished, with its players and whole history. \
             This cannot be undone. A finished game's result stops counting towards its decks' \
             records (get_deck_records). {GAME_DELETE_CONFIRMATION}"
        ),
        input_schema::<DeleteLifeGameInput>(),
    )
    .with_title("Delete a life-counter game")
    .with_annotations(write("Delete a life-counter game", true))
}

/// The core's request, refusing an edit that names nothing to change.
fn request(input: UpdateLifeGameInput) -> Result<UpdateLifeSessionRequest, ToolFailure> {
    if input.name.is_none() && input.format.is_none() && input.counters.is_none() {
        return Err(ToolFailure::new(
            "give at least one of name, format or counters to change",
        ));
    }
    Ok(UpdateLifeSessionRequest {
        name: input.name,
        format: input.format,
        layout: None,
        counters: input
            .counters
            .map(|counters| counters.iter().map(|c| c.slug().to_string()).collect()),
    })
}

pub async fn update(
    ctx: &ToolContext<'_>,
    input: UpdateLifeGameInput,
) -> Result<LifeGameDetail, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let game_id = input.game_id;
    let request = request(input)?;
    let user_id = ctx.principal.user.id;
    update_session_for(ctx.state, user_id, &game, game_id, request).await?;
    let detail = get_session_for(ctx.state, user_id, &game, game_id).await?;
    Ok(view::detail(ctx.links, detail))
}

pub async fn delete(
    ctx: &ToolContext<'_>,
    input: DeleteLifeGameInput,
) -> Result<DeletedLifeGame, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let user_id = ctx.principal.user.id;
    // Read first (the same owner-scoped `load_session`, so a foreign or unknown game is the one
    // not-found) to report what is about to go.
    let session = get_session_for(ctx.state, user_id, &game, input.game_id)
        .await?
        .session;
    delete_session_for(ctx.state, user_id, &game, input.game_id).await?;
    let finished = session.status == STATUS_FINISHED;
    Ok(DeletedLifeGame {
        deleted: true,
        game_id: session.id,
        deck_records_changed: finished && session.players.iter().any(|p| p.deck_id.is_some()),
        name: session.name,
        format: session.format,
        status: session.status,
        players: session.players.into_iter().map(|p| p.name).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(
        name: Option<&str>,
        format: Option<&str>,
        counters: Option<Vec<TrackedCounter>>,
    ) -> UpdateLifeGameInput {
        UpdateLifeGameInput {
            game_id: 1,
            name: name.map(str::to_string),
            format: format.map(str::to_string),
            counters,
            game: None,
        }
    }

    #[test]
    fn an_edit_names_something_and_never_a_layout() {
        assert!(request(input(None, None, None)).is_err());
        let cleared = request(input(Some(""), None, None)).unwrap();
        assert_eq!(
            cleared.name.as_deref(),
            Some(""),
            "blank clears, in the core"
        );
        assert_eq!(cleared.format, None);
        assert_eq!(cleared.layout, None);
        let off = request(input(None, None, Some(Vec::new()))).unwrap();
        assert_eq!(off.counters, Some(Vec::new()), "[] turns every counter off");
        let some = request(input(
            None,
            Some("commander"),
            Some(vec![
                TrackedCounter::CommanderDamage,
                TrackedCounter::Poison,
            ]),
        ))
        .unwrap();
        assert_eq!(
            some.counters,
            Some(vec!["commander_damage".to_string(), "poison".to_string()])
        );
        assert_eq!(some.layout, None);
    }
}
