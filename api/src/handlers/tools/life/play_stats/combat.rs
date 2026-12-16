//! The pure combat fold: commander damage dealt and taken by the seats playing the caller's
//! decks, how those seats went out when they lost, the knockouts they dealt, and who dealt them
//! lethal commander damage — the only counter that names a source. Reads only the per-chain
//! totals the loader summed in SQL.

use std::collections::{HashMap, HashSet};

use sea_orm::prelude::DateTimeUtc;

use super::super::RESULT_LOSS;
use super::super::counters::{
    COMMANDER_DAMAGE_LETHAL, COUNTER_COMMANDER_DAMAGE, COUNTER_POISON, POISON_LETHAL,
};
use super::dto::{LifeCombatStats, LifeLethalSource, LifeLossCauses};
use super::fold::{ChainTotal, Inputs, SeatRow};

/// How many "who dealt lethal commander damage" rows reach the wire; the total is exact.
pub(super) const MAX_LETHAL_SOURCES: usize = 10;

/// The source seats of every lethal commander-damage chain — what the loader resolves
/// commander names for before folding.
pub(super) fn lethal_source_ids(chains: &[ChainTotal]) -> Vec<i32> {
    let mut ids: Vec<i32> = chains
        .iter()
        .filter(|c| c.counter == COUNTER_COMMANDER_DAMAGE && c.total >= lethal_cmd())
        .filter_map(|c| c.source_player_id)
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

fn lethal_cmd() -> i64 {
    i64::from(COMMANDER_DAMAGE_LETHAL)
}

/// How a losing seat went out, by the precedence the wire documents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LossCause {
    CommanderDamage,
    Poison,
    Life,
    NotRecorded,
}

/// The cause of a loss from the seat's final numbers: the most commander damage it took from
/// any **one** source, its poison, and its life.
pub(super) fn loss_cause(max_commander_damage: i64, poison: i64, life: i32) -> LossCause {
    if max_commander_damage >= lethal_cmd() {
        LossCause::CommanderDamage
    } else if poison >= i64::from(POISON_LETHAL) {
        LossCause::Poison
    } else if life <= 0 {
        LossCause::Life
    } else {
        LossCause::NotRecorded
    }
}

pub(super) fn combat(inputs: &Inputs, mine: &HashSet<i32>) -> LifeCombatStats {
    let seats: HashMap<i32, &SeatRow> = inputs.seats.iter().map(|s| (s.id, s)).collect();
    let started: HashMap<i32, DateTimeUtc> =
        inputs.games.iter().map(|g| (g.id, g.started_at)).collect();

    // Per target seat: its commander-damage chains (by source) and its poison.
    let mut damage_to: HashMap<i32, Vec<(Option<i32>, i64)>> = HashMap::new();
    let mut poison: HashMap<i32, i64> = HashMap::new();
    let mut sessions_with_damage: HashSet<i32> = HashSet::new();
    let mut dealt = 0i64;
    let mut taken = 0i64;
    for chain in &inputs.chains {
        // A chain always hangs off a seat of a loaded game; skip defensively if not.
        let Some(target) = seats.get(&chain.player_id) else {
            continue;
        };
        if chain.counter == COUNTER_POISON {
            *poison.entry(target.id).or_default() += chain.total;
        } else if chain.counter == COUNTER_COMMANDER_DAMAGE {
            if chain.total != 0 {
                sessions_with_damage.insert(target.session_id);
            }
            damage_to
                .entry(target.id)
                .or_default()
                .push((chain.source_player_id, chain.total));
            if mine.contains(&target.id) {
                taken += chain.total;
            }
            if chain.source_player_id.is_some_and(|s| mine.contains(&s)) {
                dealt += chain.total;
            }
        }
    }

    let tracking: HashSet<i32> = inputs
        .games
        .iter()
        .filter(|g| g.tracks_commander_damage)
        .map(|g| g.id)
        .collect();
    let games = inputs
        .seats
        .iter()
        .filter(|s| mine.contains(&s.id))
        .map(|s| s.session_id)
        .filter(|id| tracking.contains(id) || sessions_with_damage.contains(id))
        .collect::<HashSet<_>>()
        .len() as i64;

    // Knockouts dealt: any losing seat that took lethal damage from one of these seats.
    let knockouts = inputs
        .seats
        .iter()
        .filter(|s| s.result == RESULT_LOSS)
        .filter(|s| {
            damage_to.get(&s.id).is_some_and(|chains| {
                chains.iter().any(|(source, total)| {
                    *total >= lethal_cmd() && source.is_some_and(|id| mine.contains(&id))
                })
            })
        })
        .count() as i64;

    let mut losses = LifeLossCauses::default();
    // (name key, playing key) → (knockouts, newest start, name, playing); `None` = unknown.
    type Group = (i64, Option<DateTimeUtc>, Option<String>, Option<String>);
    let mut sources: HashMap<Option<(String, String)>, Group> = HashMap::new();
    for seat in inputs
        .seats
        .iter()
        .filter(|s| mine.contains(&s.id) && s.result == RESULT_LOSS)
    {
        let chains = damage_to.get(&seat.id).map(Vec::as_slice).unwrap_or(&[]);
        // The heaviest single source (ties → the lowest seat id, so the answer is stable).
        let heaviest = chains
            .iter()
            .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
            .copied();
        let max_damage = heaviest.map(|(_, total)| total).unwrap_or(0);
        let cause = loss_cause(
            max_damage,
            poison.get(&seat.id).copied().unwrap_or(0),
            seat.life,
        );
        match cause {
            LossCause::CommanderDamage => losses.commander_damage += 1,
            LossCause::Poison => losses.poison += 1,
            LossCause::Life => losses.life += 1,
            LossCause::NotRecorded => losses.not_recorded += 1,
        }
        if cause != LossCause::CommanderDamage {
            continue;
        }
        // Who dealt it — the source seat as it sat at *this* table, or unknown when it no
        // longer resolves (it left the table; the link is FK-less).
        let source = heaviest
            .and_then(|(source, _)| source)
            .and_then(|id| seats.get(&id))
            .filter(|s| s.session_id == seat.session_id);
        let (key, name, playing, when) = match source {
            Some(source) => {
                let name = source.name.trim().to_string();
                let playing = playing_label(source, inputs);
                let key = (
                    name.to_lowercase(),
                    playing.as_deref().unwrap_or("").to_lowercase(),
                );
                (
                    Some(key),
                    Some(name),
                    playing,
                    started.get(&source.session_id).copied(),
                )
            }
            None => (None, None, None, None),
        };
        let group = sources.entry(key).or_insert((0, None, None, None));
        group.0 += 1;
        if group.1.is_none() || when > group.1 {
            group.1 = when;
            group.2 = name;
            group.3 = playing;
        }
    }

    let lethal_sources_total = sources.len() as i64;
    let mut lethal_sources: Vec<LifeLethalSource> = sources
        .into_values()
        .map(|(knockouts, _, name, playing)| LifeLethalSource {
            name,
            playing,
            knockouts,
        })
        .collect();
    lethal_sources.sort_by(|a, b| {
        b.knockouts
            .cmp(&a.knockouts)
            .then_with(|| a.name.is_none().cmp(&b.name.is_none()))
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.playing.cmp(&b.playing))
    });
    lethal_sources.truncate(MAX_LETHAL_SOURCES);

    let per_game = |total: i64| (games > 0).then(|| total as f64 / games as f64);
    LifeCombatStats {
        games,
        damage_dealt: dealt,
        damage_taken: taken,
        dealt_per_game: per_game(dealt),
        taken_per_game: per_game(taken),
        knockouts,
        losses,
        lethal_sources,
        lethal_sources_total,
    }
}

/// What a source seat was playing: the caller's deck's name, else its commander's card name.
fn playing_label(seat: &SeatRow, inputs: &Inputs) -> Option<String> {
    seat.deck_id
        .and_then(|id| inputs.decks.get(&id))
        .map(|d| d.name.clone())
        .or_else(|| {
            seat.commander_card_id
                .and_then(|id| inputs.commander_names.get(&id))
                .cloned()
        })
}
