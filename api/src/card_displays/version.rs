//! The opaque `version` of what a display should be showing: a digest of the stored intent
//! and the panel it is rendered for, so it is the same on every instance with no counter to
//! keep in step. Pure.

use sha2::{Digest, Sha256};

use super::{panel::Panel, render::RENDER_VERSION, states::Intent};

/// 16 lowercase hex characters over (device id, revision, game, card id, face, width, height,
/// bits, rotation, render version). "Nothing to show" — `intent: None` — has a version too.
pub fn version_of(
    device_id: i32,
    revision: i64,
    intent: Option<&Intent>,
    panel: Option<Panel>,
) -> String {
    digest(device_id, revision, intent, panel, RENDER_VERSION)
}

fn digest(
    device_id: i32,
    revision: i64,
    intent: Option<&Intent>,
    panel: Option<Panel>,
    render_version: u32,
) -> String {
    // Debug-formatted fields: strings are quoted and escaped, so no two inputs share a form.
    let canonical = format!(
        "{:?}",
        (
            device_id,
            revision,
            intent.map(|i| (i.game.as_str(), i.card_id.as_str(), i.face)),
            panel.map(|p| (p.width, p.height, p.bits, p.rotation)),
            render_version,
        )
    );
    let hash = Sha256::digest(canonical.as_bytes());
    hash.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn intent(game: &str, card_id: &str, face: i32) -> Intent {
        Intent {
            game: game.into(),
            card_id: card_id.into(),
            face,
            sent_at: chrono::DateTime::UNIX_EPOCH,
        }
    }

    #[test]
    fn every_input_moves_the_version_and_nothing_else_does() {
        let panel = Panel::new(800, 480, 1, 0).unwrap();
        let card = intent("mtg", "abc", 0);
        let base = digest(7, 3, Some(&card), Some(panel), 1);
        assert_eq!(base.len(), 16);
        assert!(
            base.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        );
        // Deterministic, and blind to `sent_at` (the revision already moves on every send).
        let mut later = card.clone();
        later.sent_at = chrono::Utc::now();
        assert_eq!(base, digest(7, 3, Some(&later), Some(panel), 1));

        let with = |f: fn(&mut Panel)| {
            let mut other = panel;
            f(&mut other);
            digest(7, 3, Some(&card), Some(other), 1)
        };
        let mut all = vec![
            base,
            digest(8, 3, Some(&card), Some(panel), 1),
            digest(7, 4, Some(&card), Some(panel), 1),
            digest(7, 3, Some(&intent("xyz", "abc", 0)), Some(panel), 1),
            digest(7, 3, Some(&intent("mtg", "abd", 0)), Some(panel), 1),
            digest(7, 3, Some(&intent("mtg", "abc", 1)), Some(panel), 1),
            digest(7, 3, Some(&intent("mt", "gabc", 0)), Some(panel), 1),
            digest(7, 3, None, Some(panel), 1),
            digest(7, 4, None, Some(panel), 1),
            digest(7, 3, Some(&card), None, 1),
            with(|p| p.width = 792),
            with(|p| p.height = 472),
            with(|p| p.bits = 2),
            with(|p| p.rotation = 90),
            digest(7, 3, Some(&card), Some(panel), 2),
        ];
        let count = all.len();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), count, "two inputs share a version");
    }
}
