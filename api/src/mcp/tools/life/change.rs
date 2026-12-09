//! `change_life` and `undo_life_change`: record changes on an active tracked game through
//! `adjust_life_for` (one event per item, so each is individually undoable) and remove one
//! through `undo_life_event_for` — the REST `…/players/{id}/life` and `…/events/{id}` cores.
//!
//! `change_life` mirrors `add_cards`: every item's shape and range is validated before
//! anything is written (one bad item refuses the whole call); after that each item goes
//! through the core on its own, and a per-item failure (an unknown player, an untracked
//! counter, …) is reported on that item while the others still apply.
//!
//! Both are write tools (`server.rs` refuses them for a read-only credential) and the
//! owner-approved confirmation carve-out: the user's stated change is the instruction
//! ([`super::STATED_CHANGE`]).

use std::collections::HashMap;

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::handlers::tools::life::counters::{
    COUNTER_COMMANDER_DAMAGE, COUNTER_ENERGY, COUNTER_EXPERIENCE, COUNTER_LIFE, COUNTER_POISON,
    has_source, validate_value,
};
use crate::handlers::tools::life::{
    AdjustLifeRequest, adjust_life_for, load_session, require_active, seats_of,
    undo_life_event_for, validate_delta,
};

use super::super::{
    ToolContext, ToolFailure, app_error_message, input_schema, resolve_game, write,
};
use super::STATED_CHANGE;
use super::view::{self, LifeGameDetail};

pub const CHANGE_NAME: &str = "change_life";
pub const UNDO_NAME: &str = "undo_life_change";
/// Most changes in one `change_life` call.
pub const MAX_CHANGES: usize = 20;

/// Which of a player's numbers a change moves.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "snake_case")]
pub enum LifeCounter {
    /// Life total (may go negative).
    #[default]
    Life,
    Poison,
    Energy,
    Experience,
    /// Damage dealt to this player by `source_player_id`'s commander.
    CommanderDamage,
}

impl LifeCounter {
    fn slug(self) -> &'static str {
        match self {
            Self::Life => COUNTER_LIFE,
            Self::Poison => COUNTER_POISON,
            Self::Energy => COUNTER_ENERGY,
            Self::Experience => COUNTER_EXPERIENCE,
            Self::CommanderDamage => COUNTER_COMMANDER_DAMAGE,
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct ChangeLifeInput {
    /// The tracked game's `id` (from list_life_games). It must be active.
    pub game_id: i32,
    /// The changes, 1–20. Each is recorded as its own change (undoable on its own).
    #[schemars(length(min = 1, max = 20))]
    pub changes: Vec<LifeChangeItem>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct LifeChangeItem {
    /// The player's id (from the game's players).
    pub player_id: i32,
    /// A relative change: -5 for "lost 5", 3 for "gained 3" (-1000 to 1000). Give exactly one
    /// of delta / set_to.
    #[serde(default)]
    #[schemars(range(min = -1000, max = 1000))]
    #[schemars(with = "i32")]
    pub delta: Option<i32>,
    /// An absolute value: "I'm at 34" is set_to 34. Give exactly one of delta / set_to.
    #[serde(default)]
    #[schemars(with = "i32")]
    pub set_to: Option<i32>,
    /// Which number moves: "life" (default), "poison", "energy", "experience" or
    /// "commander_damage". A counter the game isn't tracking fails on that item.
    #[serde(default)]
    #[schemars(with = "LifeCounter")]
    pub counter: Option<LifeCounter>,
    /// For commander_damage only (required there): the player whose commander dealt it.
    #[serde(default)]
    #[schemars(with = "i32")]
    pub source_player_id: Option<i32>,
}

#[derive(Debug, Serialize)]
pub struct ChangeLifeOutput {
    pub game_id: i32,
    pub changes: Vec<ChangeResult>,
}

/// One item's outcome: the counter's resulting value and the change's `event_id` (for
/// undo_life_change), or the `error` that stopped it (nothing recorded for that item).
#[derive(Debug, Serialize)]
pub struct ChangeResult {
    pub player_id: i32,
    pub player_name: Option<String>,
    pub counter: LifeCounter,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_player_id: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_player_name: Option<String>,
    /// The counter's value after this change.
    pub value: Option<i32>,
    pub event_id: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct UndoLifeChangeInput {
    /// The tracked game's `id`. It must be active.
    pub game_id: i32,
    /// The change's `event_id` (from change_life, or get_life_game's history — older changes
    /// are on its later `history_page`s).
    pub event_id: i32,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

pub fn change_tool() -> Tool {
    Tool::new(
        CHANGE_NAME,
        format!(
            "Record life or counter changes on an active tracked game. Each change moves one \
             player's life (default) or poison / energy / experience / commander damage \
             (with source_player_id, the player whose commander dealt it) by `delta`, or sets \
             it to `set_to`. Commander damage does not change life — record both if the user \
             says both. Returns each change's resulting value and event_id (for \
             undo_life_change); a change that fails is reported on its item and the others \
             still apply. {STATED_CHANGE}"
        ),
        input_schema::<ChangeLifeInput>(),
    )
    .with_title("Change life")
    .with_annotations(write("Change life", false))
}

pub fn undo_tool() -> Tool {
    Tool::new(
        UNDO_NAME,
        format!(
            "Undo one recorded change on an active tracked game, by its event_id (from \
             change_life, or get_life_game's history — page back with its history_page to \
             find an older change); the player's later values are re-derived. Returns the \
             game as it now stands. \
             {STATED_CHANGE}"
        ),
        input_schema::<UndoLifeChangeInput>(),
    )
    .with_title("Undo a life change")
    .with_annotations(write("Undo a life change", true))
}

/// A validated item, ready for the core.
struct Planned {
    player_id: i32,
    counter: LifeCounter,
    source_player_id: Option<i32>,
    request: AdjustLifeRequest,
}

/// Validate every item before anything is written: one malformed item refuses the call.
fn plan(changes: &[LifeChangeItem]) -> Result<Vec<Planned>, ToolFailure> {
    if changes.is_empty() || changes.len() > MAX_CHANGES {
        return Err(ToolFailure::new(format!(
            "changes must contain between 1 and {MAX_CHANGES} entries"
        )));
    }
    changes
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let n = index + 1;
            let counter = item.counter.unwrap_or_default();
            let slug = counter.slug();
            let invalid =
                |e: AppError| ToolFailure::new(format!("change {n}: {}", app_error_message(&e)));
            match (item.delta, item.set_to) {
                (Some(delta), None) => {
                    validate_delta(delta).map_err(invalid)?;
                }
                (None, Some(value)) => {
                    validate_value(slug, value).map_err(invalid)?;
                }
                _ => {
                    return Err(ToolFailure::new(format!(
                        "change {n}: give exactly one of delta or set_to"
                    )));
                }
            }
            match (has_source(slug), item.source_player_id) {
                (true, None) => {
                    return Err(ToolFailure::new(format!(
                        "change {n}: commander_damage needs source_player_id (the player whose \
                         commander dealt it)"
                    )));
                }
                (false, Some(_)) => {
                    return Err(ToolFailure::new(format!(
                        "change {n}: source_player_id is only for commander_damage"
                    )));
                }
                (true, Some(source)) if source == item.player_id => {
                    return Err(ToolFailure::new(format!(
                        "change {n}: a player's own commander doesn't deal them commander damage"
                    )));
                }
                _ => {}
            }
            Ok(Planned {
                player_id: item.player_id,
                counter,
                source_player_id: item.source_player_id,
                request: AdjustLifeRequest {
                    delta: item.delta,
                    life: item.set_to,
                    counter: Some(slug.to_string()),
                    source_player_id: item.source_player_id,
                },
            })
        })
        .collect()
}

pub async fn change(
    ctx: &ToolContext<'_>,
    input: ChangeLifeInput,
) -> Result<ChangeLifeOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let planned = plan(&input.changes)?;
    let user_id = ctx.principal.user.id;

    // The ownership + finished-game gates once for the whole call (the core re-checks both
    // per item, under its lock): a foreign game is the core's not-found, a finished one its
    // conflict — whole-call failures, since no item could apply.
    let session = load_session(ctx.state, user_id, &game, input.game_id).await?;
    require_active(&session)?;
    let names: HashMap<i32, String> = seats_of(&ctx.state.db, session.id)
        .await?
        .into_iter()
        .map(|seat| (seat.id, seat.name))
        .collect();

    let mut changes = Vec::with_capacity(planned.len());
    for Planned {
        player_id,
        counter,
        source_player_id,
        request,
    } in planned
    {
        let mut result = ChangeResult {
            player_id,
            player_name: names.get(&player_id).cloned(),
            counter,
            source_player_id,
            source_player_name: source_player_id.and_then(|id| names.get(&id).cloned()),
            value: None,
            event_id: None,
            error: None,
        };
        match adjust_life_for(ctx.state, user_id, &game, session.id, player_id, request).await {
            Ok(change) => {
                result.value = Some(match change.counter {
                    Some(counter) => counter.value,
                    None => change.player.life,
                });
                result.event_id = Some(change.event.id);
                result.player_name = Some(change.player.name);
            }
            Err(error) => result.error = Some(app_error_message(&error)),
        }
        changes.push(result);
    }
    Ok(ChangeLifeOutput {
        game_id: session.id,
        changes,
    })
}

pub async fn undo(
    ctx: &ToolContext<'_>,
    input: UndoLifeChangeInput,
) -> Result<LifeGameDetail, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let detail = undo_life_event_for(
        ctx.state,
        ctx.principal.user.id,
        &game,
        input.game_id,
        input.event_id,
    )
    .await?;
    Ok(view::detail(ctx.links, detail))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(delta: Option<i32>, set_to: Option<i32>) -> LifeChangeItem {
        LifeChangeItem {
            player_id: 1,
            delta,
            set_to,
            counter: None,
            source_player_id: None,
        }
    }

    #[test]
    fn changes_are_one_to_twenty() {
        assert!(plan(&[]).is_err());
        let twenty: Vec<_> = (0..20).map(|_| item(Some(-1), None)).collect();
        assert_eq!(plan(&twenty).unwrap().len(), 20);
        let over: Vec<_> = (0..21).map(|_| item(Some(-1), None)).collect();
        let ToolFailure(message) = plan(&over).err().unwrap();
        assert!(message.contains("between 1 and 20"), "{message}");
    }

    #[test]
    fn each_change_is_exactly_one_of_delta_or_set_to_within_range() {
        assert!(plan(&[item(None, None)]).is_err());
        assert!(plan(&[item(Some(1), Some(1))]).is_err());
        assert!(plan(&[item(Some(-1000), None)]).is_ok());
        assert!(plan(&[item(Some(1001), None)]).is_err());
        assert!(plan(&[item(Some(i32::MIN), None)]).is_err());
        assert!(
            plan(&[item(None, Some(-20))]).is_ok(),
            "life may go negative"
        );
        let poison = LifeChangeItem {
            counter: Some(LifeCounter::Poison),
            ..item(None, Some(-1))
        };
        assert!(plan(&[poison]).is_err(), "no other counter may");
        // One bad item refuses the whole call, naming it.
        let ToolFailure(message) = plan(&[item(Some(-1), None), item(None, None)])
            .err()
            .unwrap();
        assert!(message.starts_with("change 2:"), "{message}");
    }

    #[test]
    fn a_source_is_required_for_commander_damage_and_refused_elsewhere() {
        let damage = |source: Option<i32>| LifeChangeItem {
            counter: Some(LifeCounter::CommanderDamage),
            source_player_id: source,
            ..item(Some(5), None)
        };
        assert!(plan(&[damage(None)]).is_err());
        assert!(plan(&[damage(Some(1))]).is_err(), "not from yourself");
        let planned = plan(&[damage(Some(2))]).unwrap();
        assert_eq!(
            planned[0].request.counter.as_deref(),
            Some("commander_damage")
        );
        assert_eq!(planned[0].request.source_player_id, Some(2));
        let life_with_source = LifeChangeItem {
            source_player_id: Some(2),
            ..item(Some(-1), None)
        };
        assert!(plan(&[life_with_source]).is_err());
    }

    #[test]
    fn set_to_becomes_the_cores_absolute_life_field() {
        let planned = plan(&[item(None, Some(34))]).unwrap();
        assert_eq!(planned[0].request.life, Some(34));
        assert_eq!(planned[0].request.delta, None);
        assert_eq!(planned[0].request.counter.as_deref(), Some("life"));
    }
}
