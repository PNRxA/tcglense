//! Unit tests for the pure play-stats folds (`fold.rs`, `combat.rs`).

use chrono::{TimeZone, Utc};

use std::collections::HashMap;

use sea_orm::prelude::DateTimeUtc;

use super::super::counters::COUNTER_COMMANDER_DAMAGE;
use super::super::{RESULT_LOSS, RESULT_NONE, RESULT_WIN};
use super::combat::{LossCause, lethal_source_ids, loss_cause};
use super::dto::{LifeFormatCount, LifeLethalSource, LifeLossCauses, LifeWinRecord};
use super::fold::{ChainTotal, GameRow, Inputs, OwnedDeck, SeatRow, fold, month_series};
use crate::handlers::decks::DeckCommanderResponse;

fn at(y: i32, m: u32, d: u32) -> DateTimeUtc {
    Utc.with_ymd_and_hms(y, m, d, 12, 0, 0)
        .single()
        .expect("date")
}

fn game(id: i32, format: Option<&str>, started: DateTimeUtc, minutes: Option<i64>) -> GameRow {
    GameRow {
        id,
        format: format.map(str::to_string),
        tracks_commander_damage: format.is_some_and(|f| f.eq_ignore_ascii_case("commander")),
        started_at: started,
        finished_at: minutes.map(|m| started + chrono::Duration::minutes(m)),
    }
}

fn seat(
    id: i32,
    session: i32,
    position: i32,
    name: &str,
    deck: Option<i32>,
    result: &str,
) -> SeatRow {
    SeatRow {
        id,
        session_id: session,
        position,
        name: name.to_string(),
        deck_id: deck,
        commander_card_id: None,
        life: 10,
        result: result.to_string(),
    }
}

fn deck(name: &str, commanders: &[(&str, &str)]) -> OwnedDeck {
    OwnedDeck {
        name: name.to_string(),
        commanders: commanders
            .iter()
            .map(|(id, name)| DeckCommanderResponse {
                card_id: id.to_string(),
                name: name.to_string(),
            })
            .collect(),
    }
}

fn cmd(player: i32, source: Option<i32>, total: i64) -> ChainTotal {
    ChainTotal {
        player_id: player,
        source_player_id: source,
        counter: COUNTER_COMMANDER_DAMAGE.to_string(),
        total,
    }
}

#[test]
fn nothing_played_is_null_rates_and_empty_lists_never_zero_percent() {
    let stats = fold(&Inputs::default());
    assert_eq!(stats.tracked.games, 0);
    assert!(stats.tracked.average_seconds.is_none());
    assert!(stats.tracked.by_month.is_empty());
    assert_eq!(stats.your_decks.summary.games, 0);
    assert_eq!(stats.your_decks.summary.win_rate, None);
    assert_eq!(stats.combat.dealt_per_game, None);
}

#[test]
fn a_zero_win_record_is_zero_percent_and_an_unplayed_one_is_null() {
    let mut lost = LifeWinRecord::default();
    lost.add(RESULT_LOSS);
    assert_eq!(lost.finish().win_rate, Some(0.0));
    assert_eq!(LifeWinRecord::default().finish().win_rate, None);
}

#[test]
fn only_seats_with_a_result_and_one_of_your_decks_are_yours() {
    let decks = HashMap::from([(1, deck("Atraxa", &[]))]);
    let inputs = Inputs {
        games: vec![game(10, None, at(2026, 1, 1), Some(30))],
        seats: vec![
            seat(1, 10, 0, "Me", Some(1), RESULT_WIN),
            // Someone else's (or a deleted) deck id: not in `decks`, never counted.
            seat(2, 10, 1, "Them", Some(99), RESULT_LOSS),
            seat(3, 10, 2, "Guest", None, RESULT_LOSS),
            // One of your decks, but no recorded result: not yours either.
            seat(4, 10, 3, "Unscored", Some(1), RESULT_NONE),
        ],
        decks,
        ..Inputs::default()
    };
    let stats = fold(&inputs);
    assert_eq!(stats.your_decks.summary.games, 1);
    assert_eq!(stats.your_decks.summary.wins, 1);
    assert_eq!(stats.your_decks.summary.win_rate, Some(1.0));
    assert_eq!(stats.your_decks.tables, 1);
    assert_eq!(stats.your_decks.shared_table_games, 0);
    assert_eq!(stats.your_decks.by_seat.len(), 1);
    assert_eq!(stats.your_decks.by_seat[0].position, 0);
    assert_eq!(stats.your_decks.by_pod_size[0].players, 4);
}

#[test]
fn decks_sharing_a_commander_merge_partners_are_one_key_and_none_is_one_bucket() {
    let decks = HashMap::from([
        (1, deck("Atraxa A", &[("atx", "Atraxa")])),
        (2, deck("Atraxa B", &[("atx", "Atraxa")])),
        // Partners listed in either order are the same pair.
        (3, deck("Pair 1", &[("thr", "Thrasios"), ("tym", "Tymna")])),
        (4, deck("Pair 2", &[("tym", "Tymna"), ("thr", "Thrasios")])),
        (5, deck("Modern", &[])),
        (6, deck("Pauper", &[])),
    ]);
    let mut seats = Vec::new();
    let mut games = Vec::new();
    for (i, deck_id) in [1, 2, 3, 4, 5, 6, 1].into_iter().enumerate() {
        let session = 100 + i as i32;
        games.push(game(session, Some("commander"), at(2026, 1, 1), Some(20)));
        seats.push(seat(
            i as i32 + 1,
            session,
            0,
            "Me",
            Some(deck_id),
            RESULT_WIN,
        ));
    }
    let stats = fold(&Inputs {
        games,
        seats,
        decks,
        ..Inputs::default()
    });
    let rows = &stats.your_decks.by_commander;
    assert_eq!(rows.len(), 3, "{rows:?}");
    assert_eq!(rows[0].record.games, 3);
    assert_eq!(rows[0].decks, 2);
    assert_eq!(rows[0].commanders[0].name, "Atraxa");
    let pair = rows
        .iter()
        .find(|r| r.commanders.len() == 2)
        .expect("pair row");
    assert_eq!(pair.record.games, 2);
    assert_eq!(pair.decks, 2);
    let none = rows
        .iter()
        .find(|r| r.commanders.is_empty())
        .expect("no-commander row");
    assert_eq!(none.record.games, 2);
    assert_eq!(none.decks, 2);
}

#[test]
fn the_same_commander_in_different_printings_is_one_row() {
    let decks = HashMap::from([
        (1, deck("Krenko A", &[("krenko-m19", "Krenko, Mob Boss")])),
        (2, deck("Krenko B", &[("krenko-ddt", "krenko, mob boss")])),
    ]);
    let inputs = Inputs {
        games: vec![
            game(10, Some("commander"), at(2026, 1, 1), Some(20)),
            game(11, Some("commander"), at(2026, 1, 2), Some(20)),
        ],
        seats: vec![
            seat(1, 10, 0, "Me", Some(2), RESULT_WIN),
            seat(2, 11, 0, "Me", Some(1), RESULT_LOSS),
        ],
        decks,
        ..Inputs::default()
    };
    let rows = fold(&inputs).your_decks.by_commander;
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].decks, 2);
    assert_eq!(rows[0].record.games, 2);
    // The lowest deck id's command zone is the one shown.
    assert_eq!(rows[0].commanders[0].card_id, "krenko-m19");
}

#[test]
fn combat_games_count_only_tables_that_tracked_commander_damage() {
    let decks = HashMap::from([(1, deck("Mine", &[]))]);
    let inputs = Inputs {
        // A non-commander game with no commander-damage chains: not a combat game.
        games: vec![game(10, Some("modern"), at(2026, 1, 1), Some(30))],
        seats: vec![
            seat(1, 10, 0, "Me", Some(1), RESULT_LOSS),
            seat(2, 10, 1, "Bob", None, RESULT_WIN),
        ],
        decks,
        ..Inputs::default()
    };
    let stats = fold(&inputs);
    assert_eq!(stats.your_decks.summary.games, 1);
    assert_eq!(stats.combat.games, 0);
    assert_eq!(stats.combat.dealt_per_game, None);
    assert_eq!(stats.combat.taken_per_game, None);
}

#[test]
fn the_loss_cause_takes_commander_damage_then_poison_then_life() {
    assert_eq!(loss_cause(21, 10, -5), LossCause::CommanderDamage);
    assert_eq!(loss_cause(20, 10, -5), LossCause::Poison);
    assert_eq!(loss_cause(20, 9, 0), LossCause::Life);
    assert_eq!(loss_cause(20, 9, 1), LossCause::NotRecorded);
    assert_eq!(loss_cause(0, 0, 40), LossCause::NotRecorded);
}

#[test]
fn lethal_damage_is_per_source_and_an_orphaned_source_is_unknown() {
    let decks = HashMap::from([(1, deck("Mine", &[("k", "Krenko")]))]);
    let mut seats = vec![
        // Game 10: Me (2) loses to Bob's commander (21 from one source).
        seat(2, 10, 0, "Me", Some(1), RESULT_LOSS),
        seat(3, 10, 1, "Bob", None, RESULT_WIN),
        // Game 11: Me (4) loses with 15 + 15 from two sources — never lethal from either.
        seat(4, 11, 0, "Me", Some(1), RESULT_LOSS),
        seat(5, 11, 1, "bob ", None, RESULT_WIN),
        seat(6, 11, 2, "Carol", None, RESULT_LOSS),
        // Game 12: Me (7) loses to a source that has left the table (id 999).
        seat(7, 12, 0, "Me", Some(1), RESULT_LOSS),
        seat(8, 12, 1, "Dan", None, RESULT_WIN),
    ];
    seats[2].life = 5;
    seats[1].commander_card_id = Some(77);
    let inputs = Inputs {
        games: vec![
            game(10, Some("commander"), at(2026, 1, 1), Some(10)),
            game(11, Some("commander"), at(2026, 2, 1), Some(10)),
            game(12, Some("commander"), at(2026, 3, 1), Some(10)),
        ],
        seats,
        decks,
        commander_names: HashMap::from([(77, "Edgar".to_string())]),
        chains: vec![
            cmd(2, Some(3), 21),
            cmd(4, Some(5), 15),
            cmd(4, Some(6), 15),
            // Me dealt lethal to Carol in game 11: a knockout by your deck.
            cmd(6, Some(4), 22),
            cmd(7, Some(999), 25),
        ],
    };
    let combat = fold(&inputs).combat;
    assert_eq!(combat.games, 3);
    assert_eq!(combat.damage_taken, 21 + 15 + 15 + 25);
    assert_eq!(combat.damage_dealt, 22);
    assert_eq!(combat.knockouts, 1);
    assert_eq!(
        combat.losses,
        LifeLossCauses {
            commander_damage: 2,
            poison: 0,
            life: 0,
            not_recorded: 1,
        }
    );
    assert_eq!(combat.lethal_sources_total, 2);
    assert_eq!(
        combat.lethal_sources,
        vec![
            LifeLethalSource {
                name: Some("Bob".to_string()),
                playing: Some("Edgar".to_string()),
                knockouts: 1,
            },
            LifeLethalSource {
                name: None,
                playing: None,
                knockouts: 1,
            },
        ]
    );
    assert_eq!(lethal_source_ids(&inputs.chains), vec![3, 4, 999]);
}

#[test]
fn source_names_fold_case_and_space_and_show_the_newest_spelling() {
    let decks = HashMap::from([(1, deck("Mine", &[]))]);
    let inputs = Inputs {
        games: vec![
            game(10, None, at(2026, 1, 1), Some(10)),
            game(11, None, at(2026, 5, 1), Some(10)),
        ],
        seats: vec![
            seat(1, 10, 0, "Me", Some(1), RESULT_LOSS),
            seat(2, 10, 1, "bob", None, RESULT_WIN),
            seat(3, 11, 0, "Me", Some(1), RESULT_LOSS),
            seat(4, 11, 1, " Bob ", None, RESULT_WIN),
        ],
        decks,
        chains: vec![cmd(1, Some(2), 21), cmd(3, Some(4), 30)],
        ..Inputs::default()
    };
    let combat = fold(&inputs).combat;
    assert_eq!(combat.lethal_sources_total, 1);
    assert_eq!(combat.lethal_sources[0].name.as_deref(), Some("Bob"));
    assert_eq!(combat.lethal_sources[0].knockouts, 2);
}

#[test]
fn the_month_series_is_contiguous_with_zero_months() {
    let series = month_series([at(2025, 11, 3), at(2026, 2, 1), at(2026, 2, 20)].into_iter());
    let months: Vec<(&str, i64)> = series.iter().map(|m| (m.month.as_str(), m.games)).collect();
    assert_eq!(
        months,
        vec![
            ("2025-11", 1),
            ("2025-12", 0),
            ("2026-01", 0),
            ("2026-02", 2)
        ]
    );
}

#[test]
fn durations_skip_unfinished_and_negative_and_take_a_median() {
    let mut backwards = game(4, None, at(2026, 1, 1), Some(10));
    backwards.finished_at = Some(backwards.started_at - chrono::Duration::minutes(5));
    let inputs = Inputs {
        games: vec![
            game(1, None, at(2026, 1, 1), Some(10)),
            game(2, None, at(2026, 1, 1), Some(30)),
            game(3, None, at(2026, 1, 1), None),
            backwards,
            game(5, None, at(2026, 1, 1), Some(60)),
            game(6, None, at(2026, 1, 1), Some(40)),
        ],
        ..Inputs::default()
    };
    let tracked = fold(&inputs).tracked;
    assert_eq!(tracked.games, 6);
    assert_eq!(tracked.timed_games, 4);
    assert_eq!(tracked.longest_seconds, Some(3600));
    assert_eq!(tracked.median_seconds, Some(35 * 60));
    assert_eq!(tracked.average_seconds, Some(35 * 60));
}

#[test]
fn formats_merge_case_insensitively_and_no_format_is_its_own_row() {
    let inputs = Inputs {
        games: vec![
            game(1, Some("commander"), at(2026, 1, 1), Some(1)),
            game(2, Some(" Commander "), at(2026, 3, 1), Some(1)),
            game(3, None, at(2026, 1, 1), Some(1)),
            game(4, Some("  "), at(2026, 1, 1), Some(1)),
        ],
        ..Inputs::default()
    };
    let formats = fold(&inputs).tracked.by_format;
    assert_eq!(
        formats,
        vec![
            LifeFormatCount {
                format: Some("Commander".to_string()),
                games: 2
            },
            LifeFormatCount {
                format: None,
                games: 2
            },
        ]
    );
}

#[test]
fn a_lent_deck_at_your_own_table_counts_twice_and_is_flagged() {
    let decks = HashMap::from([(1, deck("A", &[])), (2, deck("B", &[]))]);
    let inputs = Inputs {
        games: vec![game(1, None, at(2026, 1, 1), Some(1))],
        seats: vec![
            seat(1, 1, 0, "Me", Some(1), RESULT_WIN),
            seat(2, 1, 1, "Friend", Some(2), RESULT_LOSS),
        ],
        decks,
        ..Inputs::default()
    };
    let ours = fold(&inputs).your_decks;
    assert_eq!(ours.summary.games, 2);
    assert_eq!(ours.tables, 1);
    assert_eq!(ours.shared_table_games, 1);
    assert_eq!(ours.summary.win_rate, Some(0.5));
}
