//! `start_life_game`: open a tracked game through `create_session_for` (the REST
//! `POST /api/tools/{game}/life/sessions` core) — from a list of players, or as a rematch of
//! an earlier game (`from_game_id`, the REST `from_session_id`). Layout and rotation are never
//! arguments: a new game, or a rematch given a new seat list, gets the default layout for its
//! player count (and that layout's seat rotations); a rematch that copies the seats keeps the
//! earlier game's layout and rotations.
//!
//! A write tool: `server.rs`'s dispatch refuses it for a read-only credential.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::handlers::tools::life::{
    CreateLifeSessionRequest, LifeSeatInput, MAX_PLAYERS, create_session_for, default_layout_for,
};

use super::super::{ToolContext, ToolFailure, input_schema, resolve_game, write};
use super::START_CONFIRMATION;
use super::decks::resolve_deck_name;
use super::view::{self, LifeGameDetail};

pub const NAME: &str = "start_life_game";

/// A counter a game can track beyond life.
#[derive(Debug, Clone, Copy, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "snake_case")]
pub enum TrackedCounter {
    /// Damage from each opponent's commander (21 from one is lethal).
    CommanderDamage,
    Poison,
    Energy,
    Experience,
}

impl TrackedCounter {
    fn slug(self) -> &'static str {
        match self {
            Self::CommanderDamage => "commander_damage",
            Self::Poison => "poison",
            Self::Energy => "energy",
            Self::Experience => "experience",
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct StartLifeGameInput {
    /// An optional label for the game.
    #[serde(default)]
    #[schemars(length(max = 200))]
    #[schemars(with = "String")]
    pub name: Option<String>,
    /// The format, free text (e.g. "commander", "standard"). A Commander format turns
    /// commander damage on unless `counters` says otherwise.
    #[serde(default)]
    #[schemars(length(max = 50))]
    #[schemars(with = "String")]
    pub format: Option<String>,
    /// The life every player starts on (1–9999). Default 20, or the rematched game's.
    #[serde(default)]
    #[schemars(range(min = 1, max = 9999))]
    #[schemars(with = "i32")]
    pub starting_life: Option<i32>,
    /// Counters to track beyond life. Default: the rematched game's, else commander damage
    /// for a Commander format and none otherwise.
    #[serde(default)]
    #[schemars(with = "Vec<TrackedCounter>")]
    pub counters: Option<Vec<TrackedCounter>>,
    /// The players, in seat order (1–12). May be empty only with `from_game_id`, which then
    /// copies that game's players.
    #[serde(default)]
    #[schemars(length(max = 12))]
    pub players: Vec<StartPlayer>,
    /// Rematch: copy the players, decks/commanders, starting life and format of this earlier
    /// game (its id from list_life_games); anything given here overrides the copy.
    #[serde(default)]
    #[schemars(with = "i32")]
    pub from_game_id: Option<i32>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct StartPlayer {
    /// The player's name. Default "Player N".
    #[serde(default)]
    #[schemars(length(max = 60))]
    #[schemars(with = "String")]
    pub name: Option<String>,
    /// One of the user's decks by id. At most one of deck_id / deck_name / commander_card_id.
    #[serde(default)]
    #[schemars(with = "i32")]
    pub deck_id: Option<i32>,
    /// One of the user's decks by name (exact name, else a unique match on every word). An
    /// unknown or ambiguous name fails and lists candidates to ask the user about.
    #[serde(default)]
    #[schemars(length(min = 1, max = 200))]
    #[schemars(with = "String")]
    pub deck_name: Option<String>,
    /// The commander this player is playing, as a card `id` from search_cards — for a player
    /// whose deck the user doesn't have.
    #[serde(default)]
    #[schemars(length(min = 1, max = 200))]
    #[schemars(with = "String")]
    pub commander_card_id: Option<String>,
    /// This player's own starting life, overriding the game's.
    #[serde(default)]
    #[schemars(range(min = 1, max = 9999))]
    #[schemars(with = "i32")]
    pub starting_life: Option<i32>,
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        format!(
            "Start tracking a new game with the life counter. Give the players in seat order — \
             each optionally with one of the user's decks (deck_id, or deck_name to look it up) \
             or the commander they are playing (commander_card_id from search_cards) — or \
             from_game_id to rematch an earlier game. Returns the game with each player's id, \
             which change_life and finish_life_game take. {START_CONFIRMATION}"
        ),
        input_schema::<StartLifeGameInput>(),
    )
    .with_title("Start a life-counter game")
    .with_annotations(write("Start a life-counter game", false))
}

/// Shape checks that need no database: the seat count and each seat's single link.
fn check(input: &StartLifeGameInput) -> Result<(), ToolFailure> {
    if input.players.len() > MAX_PLAYERS {
        return Err(ToolFailure::new(format!(
            "players must contain at most {MAX_PLAYERS} entries"
        )));
    }
    if input.players.is_empty() && input.from_game_id.is_none() {
        return Err(ToolFailure::new(
            "give at least one player, or from_game_id to rematch an earlier game",
        ));
    }
    for (index, player) in input.players.iter().enumerate() {
        let decks = usize::from(player.deck_id.is_some()) + usize::from(player.deck_name.is_some());
        if decks > 1 {
            return Err(ToolFailure::new(format!(
                "player {}: give deck_id or deck_name, not both",
                index + 1
            )));
        }
        if decks == 1 && player.commander_card_id.is_some() {
            return Err(ToolFailure::new(format!(
                "player {}: a player has a deck or a commander, not both",
                index + 1
            )));
        }
    }
    Ok(())
}

/// The layout to send the core. `None` lets it choose — the per-count default for a new game,
/// the source's layout (and rotations) for a rematch that copies the seats. A rematch given a
/// *new* seat list must not inherit the source's layout: a 4-seat `pinwheel` copied onto two
/// players is an arrangement the SPA never offers, and this tool has no layout argument to
/// correct it with. So it gets the default for its own player count, stated explicitly (the
/// core would otherwise prefer the source's). The REST core's behaviour is unchanged.
fn layout_for(input: &StartLifeGameInput) -> Option<String> {
    (input.from_game_id.is_some() && !input.players.is_empty())
        .then(|| default_layout_for(input.players.len()).to_string())
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: StartLifeGameInput,
) -> Result<LifeGameDetail, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    check(&input)?;
    let user_id = ctx.principal.user.id;

    let layout = layout_for(&input);
    let mut players = Vec::with_capacity(input.players.len());
    for player in input.players {
        let deck_id = match player.deck_name.as_deref() {
            Some(name) => Some(resolve_deck_name(&ctx.state.db, user_id, &game, name).await?),
            None => player.deck_id,
        };
        players.push(LifeSeatInput {
            name: player.name,
            deck_id,
            commander_card_id: player.commander_card_id,
            starting_life: player.starting_life,
            rotation: None,
        });
    }
    let request = CreateLifeSessionRequest {
        name: input.name,
        format: input.format,
        starting_life: input.starting_life,
        layout,
        counters: input
            .counters
            .map(|counters| counters.iter().map(|c| c.slug().to_string()).collect()),
        players,
        from_session_id: input.from_game_id,
    };
    let detail = create_session_for(ctx.state, user_id, &game, request).await?;
    Ok(view::detail(ctx.links, detail))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(players: Vec<StartPlayer>, from_game_id: Option<i32>) -> StartLifeGameInput {
        StartLifeGameInput {
            name: None,
            format: None,
            starting_life: None,
            counters: None,
            players,
            from_game_id,
            game: None,
        }
    }

    #[test]
    fn a_seat_links_at_most_one_deck_or_commander() {
        let both_decks = StartPlayer {
            deck_id: Some(1),
            deck_name: Some("Elves".into()),
            ..Default::default()
        };
        assert!(check(&input(vec![both_decks], None)).is_err());
        let deck_and_commander = StartPlayer {
            deck_name: Some("Elves".into()),
            commander_card_id: Some("abc".into()),
            ..Default::default()
        };
        assert!(check(&input(vec![deck_and_commander], None)).is_err());
        let id_and_commander = StartPlayer {
            deck_id: Some(1),
            commander_card_id: Some("abc".into()),
            ..Default::default()
        };
        assert!(check(&input(vec![id_and_commander], None)).is_err());
        let commander = StartPlayer {
            commander_card_id: Some("abc".into()),
            ..Default::default()
        };
        assert!(check(&input(vec![commander, StartPlayer::default()], None)).is_ok());
    }

    #[test]
    fn players_are_one_to_twelve_unless_rematching() {
        assert!(check(&input(Vec::new(), None)).is_err());
        assert!(check(&input(Vec::new(), Some(3))).is_ok());
        let twelve = (0..12).map(|_| StartPlayer::default()).collect();
        assert!(check(&input(twelve, None)).is_ok());
        let thirteen = (0..13).map(|_| StartPlayer::default()).collect();
        assert!(check(&input(thirteen, None)).is_err());
    }

    #[test]
    fn only_a_rematch_with_new_seats_states_a_layout() {
        let two = || vec![StartPlayer::default(), StartPlayer::default()];
        assert_eq!(layout_for(&input(two(), None)), None);
        assert_eq!(layout_for(&input(Vec::new(), Some(3))), None);
        assert_eq!(
            layout_for(&input(two(), Some(3))).as_deref(),
            Some(default_layout_for(2))
        );
    }

    #[test]
    fn tracked_counters_use_the_cores_slugs() {
        use crate::handlers::tools::life::counters::OPTIONAL_COUNTERS;
        for counter in [
            TrackedCounter::CommanderDamage,
            TrackedCounter::Poison,
            TrackedCounter::Energy,
            TrackedCounter::Experience,
        ] {
            assert!(OPTIONAL_COUNTERS.contains(&counter.slug()));
            // The wire spelling is the slug.
            assert_eq!(
                serde_json::to_value(counter).unwrap(),
                serde_json::json!(counter.slug())
            );
        }
    }
}
