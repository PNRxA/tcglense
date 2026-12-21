//! The game as a life counter sees it — `DeviceGame` / `DevicePlayer`, field for field the
//! contract's shapes — and its `version`: an opaque content digest (SHA-256 over the
//! canonical JSON of every other field, first 8 bytes as 16 lowercase hex).
//!
//! Content-addressed on purpose: two answers carry the same version exactly when their
//! content is the same, whichever instance computed them, with no writer discipline — a
//! change the shape shows changes it, one it doesn't (commander damage, poison, a deck link,
//! `updated_at`) doesn't. The life cores' wake-ups only buy latency; correctness rides on
//! this. Keep the shape free of maps and floats (serde writes struct fields in declaration
//! order, so the JSON is canonical). Pure.

use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::entities::{life_session, life_session_player};
use crate::handlers::tools::life::{LifeSeatResponse, LifeSessionResponse};

/// One seat, as the device sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DevicePlayer {
    pub id: i32,
    pub position: i32,
    pub name: String,
    pub life: i32,
    pub starting_life: i32,
    pub rotation: i32,
    pub result: String,
}

/// One game, as the device sees it. Field order is the contract's (and the digest's).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeviceGame {
    pub id: i32,
    pub version: String,
    pub name: Option<String>,
    pub format: Option<String>,
    pub status: String,
    pub starting_life: i32,
    pub started_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    pub players: Vec<DevicePlayer>,
}

impl DeviceGame {
    /// From the stored rows (the single-game read).
    pub fn from_session(
        session: &life_session::Model,
        seats: &[life_session_player::Model],
    ) -> Self {
        Self {
            id: session.id,
            version: String::new(),
            name: session.name.clone(),
            format: session.format.clone(),
            status: session.status.clone(),
            starting_life: session.starting_life,
            started_at: session.started_at,
            finished_at: session.finished_at,
            players: seats
                .iter()
                .map(|seat| DevicePlayer {
                    id: seat.id,
                    position: seat.position,
                    name: seat.name.clone(),
                    life: seat.life,
                    starting_life: seat.starting_life,
                    rotation: seat.rotation,
                    result: seat.result.clone(),
                })
                .collect(),
        }
        .with_version()
    }

    /// From the life counter's list shape (the games list, which reads through
    /// `list_sessions_for`). Equal to [`Self::from_session`] for the same state.
    pub fn from_response(session: &LifeSessionResponse) -> Self {
        Self {
            id: session.id,
            version: String::new(),
            name: session.name.clone(),
            format: session.format.clone(),
            status: session.status.clone(),
            starting_life: session.starting_life,
            started_at: session.started_at,
            finished_at: session.finished_at,
            players: session.players.iter().map(player_from_response).collect(),
        }
        .with_version()
    }

    /// Sort the seats into display order and stamp the digest of everything else.
    fn with_version(mut self) -> Self {
        self.players.sort_by_key(|p| (p.position, p.id));
        self.version = String::new();
        // Serializing a struct of strings and integers cannot fail; an empty digest input
        // would still give a stable (if useless) version rather than a panic.
        let canonical = serde_json::to_string(&self).unwrap_or_default();
        let digest = crate::auth::secret::sha256_hex(&canonical);
        self.version = digest.get(..16).unwrap_or(&digest).to_string();
        self
    }
}

fn player_from_response(seat: &LifeSeatResponse) -> DevicePlayer {
    DevicePlayer {
        id: seat.id,
        position: seat.position,
        name: seat.name.clone(),
        life: seat.life,
        starting_life: seat.starting_life,
        rotation: seat.rotation,
        result: seat.result.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ts(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    fn session() -> life_session::Model {
        life_session::Model {
            id: 42,
            user_id: 1,
            game: "mtg".into(),
            name: Some("Friday pod".into()),
            format: Some("commander".into()),
            starting_life: 40,
            layout: "pinwheel".into(),
            counters: "commander_damage".into(),
            status: "active".into(),
            started_at: ts("2026-12-21T19:04:11.512Z"),
            finished_at: None,
            created_at: ts("2026-12-21T19:04:11.512Z"),
            updated_at: ts("2026-12-21T19:04:11.512Z"),
        }
    }

    fn seat(id: i32, position: i32, life: i32) -> life_session_player::Model {
        life_session_player::Model {
            id,
            session_id: 42,
            position,
            name: format!("Player {}", position + 1),
            deck_id: None,
            commander_card_id: None,
            starting_life: 40,
            life,
            rotation: 0,
            result: "none".into(),
            league_player_id: None,
            created_at: ts("2026-12-21T19:04:11.512Z"),
            updated_at: ts("2026-12-21T19:04:11.512Z"),
        }
    }

    #[test]
    fn the_version_is_16_hex_and_stable_for_equal_content() {
        let a = DeviceGame::from_session(&session(), &[seat(101, 0, 37), seat(102, 1, 40)]);
        let b = DeviceGame::from_session(&session(), &[seat(102, 1, 40), seat(101, 0, 37)]);
        assert_eq!(a, b, "seat order is normalised");
        assert_eq!(a.version.len(), 16);
        assert!(
            a.version
                .bytes()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        );
        assert_eq!(a.players[0].id, 101);
    }

    #[test]
    fn the_version_moves_with_everything_the_shape_shows_and_nothing_else() {
        let base = DeviceGame::from_session(&session(), &[seat(101, 0, 37), seat(102, 1, 40)]);
        let differs = |s: life_session::Model, seats: Vec<life_session_player::Model>| {
            assert_ne!(DeviceGame::from_session(&s, &seats).version, base.version);
        };
        differs(session(), vec![seat(101, 0, 36), seat(102, 1, 40)]);
        differs(session(), vec![seat(101, 1, 37), seat(102, 0, 40)]);
        differs(session(), vec![seat(101, 0, 37)]);
        differs(
            session(),
            vec![seat(101, 0, 37), seat(102, 1, 40), seat(103, 2, 40)],
        );
        let mut renamed = seat(101, 0, 37);
        renamed.name = "Alice".into();
        differs(session(), vec![renamed, seat(102, 1, 40)]);
        let mut finished = session();
        finished.status = "finished".into();
        finished.finished_at = Some(ts("2026-12-21T20:00:00Z"));
        differs(finished, vec![seat(101, 0, 37), seat(102, 1, 40)]);
        let mut retitled = session();
        retitled.name = None;
        differs(retitled, vec![seat(101, 0, 37), seat(102, 1, 40)]);

        // What the shape doesn't show: timestamps, layout, counters, deck links.
        let mut touched = session();
        touched.updated_at = ts("2027-01-01T00:00:00Z");
        touched.layout = "grid".into();
        touched.counters = String::new();
        let mut linked = seat(101, 0, 37);
        linked.deck_id = Some(9);
        linked.updated_at = ts("2027-01-01T00:00:00Z");
        assert_eq!(
            DeviceGame::from_session(&touched, &[linked, seat(102, 1, 40)]).version,
            base.version
        );
    }

    #[test]
    fn the_list_shape_and_the_row_shape_agree() {
        use crate::handlers::tools::life::{SeatRefs, session_response};
        let seats = vec![seat(101, 0, 37), seat(102, 1, 40)];
        let refs = SeatRefs {
            deck_names: Default::default(),
            commanders: Default::default(),
        };
        let response = session_response(&session(), seats.clone(), &refs);
        assert_eq!(
            DeviceGame::from_response(&response),
            DeviceGame::from_session(&session(), &seats)
        );
    }

    #[test]
    fn the_wire_shape_is_the_contracts() {
        let game = DeviceGame::from_session(&session(), &[seat(101, 0, 37)]);
        // Field order on the wire is the contract's (and the digest's canonical order).
        let text = serde_json::to_string(&game).unwrap();
        let order = [
            "\"id\"",
            "\"version\"",
            "\"name\"",
            "\"format\"",
            "\"status\"",
            "\"starting_life\"",
            "\"started_at\"",
            "\"finished_at\"",
            "\"players\"",
        ];
        let positions: Vec<usize> = order.iter().map(|k| text.find(k).unwrap()).collect();
        assert!(positions.windows(2).all(|w| w[0] < w[1]), "{text}");
        let json = serde_json::to_value(&game).unwrap();
        assert_eq!(json.as_object().unwrap().len(), order.len());
        assert_eq!(json["started_at"], "2026-12-21T19:04:11.512Z");
        assert_eq!(
            json["players"][0],
            serde_json::json!({ "id": 101, "position": 0, "name": "Player 1", "life": 37,
                "starting_life": 40, "rotation": 0, "result": "none" })
        );
    }
}
