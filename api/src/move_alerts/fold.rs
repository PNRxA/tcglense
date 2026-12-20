//! The pure half of the big-move alerts: no I/O, no clock. Three steps, each a function of its
//! inputs so the unit tests can pin them:
//!
//! 1. [`Movers::from_slices`] — one game's **shared** movers map for one window: every
//!    `(card, finish)` the two whole-day slices compare (through the trends' own pair seam,
//!    [`for_each_compared_finish`], so both noise guards apply) that moved at least
//!    [`MIN_PERCENT`] — the lowest threshold any user may pick, so every subscriber's
//!    candidates are a subset of it.
//! 2. [`pick`] — one user's movers: their held finishes (`quantity > 0` → regular,
//!    `foil_quantity > 0` → foil; etched is never a holding) that meet their own threshold,
//!    direction and price floor, minus the ones in cooldown, biggest `|%|` first. Per copy —
//!    the count only decides which finishes are candidates.
//! 3. [`digest`] — the one message a pass sends a user per game.
//!
//! All money math is integer cents; `f64` only formats the displayed percentage.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use crate::handlers::catalog::trends::slices::{
    Cents, Day, ReleaseDays, SliceRow, for_each_compared_finish,
};
use crate::handlers::shared::valuation::format_cents;
use crate::notifications::AlertNotification;

use super::settings::{MIN_PERCENT, MoveDirection, MoveSettings};

/// How many movers a multi-card digest lists by name; the rest are counted ("…and N more").
pub(crate) const DIGEST_LINES: usize = 10;

/// The body budget, in characters. Discord rejects a message over 2,000 characters and the
/// link is appended after the body (`AlertNotification::text`), so the body stays well under.
pub(crate) const BODY_BUDGET: usize = 1_700;

/// A card name longer than this is cut in a digest line (an `A // B` flip name can run long).
const NAME_CHARS: usize = 80;

/// One `(card, finish)` that moved between the window's two captures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MoveRow {
    pub(crate) card_id: i32,
    pub(crate) foil: bool,
    /// The baseline price, in cents (always positive).
    pub(crate) prev: Cents,
    /// The latest price, in cents.
    pub(crate) now: Cents,
}

impl MoveRow {
    pub(crate) fn change(&self) -> Cents {
        self.now - self.prev
    }

    /// The displayed percentage (`prev` is always positive here).
    pub(crate) fn pct(&self) -> f64 {
        self.change() as f64 / self.prev as f64 * 100.0
    }

    /// Whether `|change| / prev ≥ percent / 100`, exactly (cross-multiplied, integer).
    fn moved_at_least(&self, percent: i32) -> bool {
        self.prev > 0
            && i128::from(self.change().abs()) * 100 >= i128::from(percent) * i128::from(self.prev)
    }

    /// Whether this move meets one subscriber's settings: their direction, their threshold
    /// (inclusive — exactly at the percent counts) and their floor (the higher of the two
    /// prices must reach it, so a card that fell *from* $10 to $2 is news to a $5 floor).
    pub(crate) fn meets(&self, settings: &MoveSettings) -> bool {
        settings.direction.admits(self.change())
            && self.moved_at_least(settings.percent)
            && self.prev.max(self.now) >= settings.min_cents
    }

    pub(crate) fn finish(&self) -> &'static str {
        if self.foil { "foil" } else { "nonfoil" }
    }

    pub(crate) fn direction(&self) -> &'static str {
        if self.change() > 0 { "up" } else { "down" }
    }
}

/// One game's movers for one window: the capture dates compared and every `(card, finish)`
/// that moved at least [`MIN_PERCENT`], sorted by `(card id, foil)` for a binary search.
#[derive(Debug, Default)]
pub(crate) struct Movers {
    rows: Vec<MoveRow>,
}

impl Movers {
    /// Compare two id-sorted whole-day slices (`prev` on the baseline date, `now` on the latest)
    /// through the trends' pair seam — so an item released after the baseline and an
    /// implausible pair are dropped exactly as the market trends drop them — keeping the pairs
    /// that moved at least [`MIN_PERCENT`].
    pub(crate) fn from_slices(
        prev: &[SliceRow],
        now: &[SliceRow],
        releases: &ReleaseDays,
        baseline: Day,
    ) -> Self {
        let mut rows = Vec::new();
        for_each_compared_finish(prev, now, releases, baseline, |card_id, foil, prev, now| {
            let row = MoveRow {
                card_id,
                foil,
                prev,
                now,
            };
            if row.moved_at_least(MIN_PERCENT) {
                rows.push(row);
            }
        });
        rows.sort_unstable_by_key(|row| (row.card_id, row.foil));
        rows.shrink_to_fit();
        Self { rows }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.rows.len()
    }

    fn get(&self, card_id: i32, foil: bool) -> Option<MoveRow> {
        self.rows
            .binary_search_by_key(&(card_id, foil), |row| (row.card_id, row.foil))
            .ok()
            .map(|at| self.rows[at])
    }
}

/// A collection row reduced to what the fold needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Holding {
    pub(crate) card_id: i32,
    pub(crate) quantity: i32,
    pub(crate) foil_quantity: i32,
}

/// The biggest `|%|` first, exactly (cross-multiplied), then the bigger cent move, then card id
/// and regular before foil — a total, stable order.
fn biggest_first(a: &MoveRow, b: &MoveRow) -> Ordering {
    let lhs = i128::from(b.change().abs()) * i128::from(a.prev);
    let rhs = i128::from(a.change().abs()) * i128::from(b.prev);
    lhs.cmp(&rhs)
        .then(b.change().abs().cmp(&a.change().abs()))
        .then(a.card_id.cmp(&b.card_id))
        .then(a.foil.cmp(&b.foil))
}

/// One subscriber's movers: each held finish that is in `movers` and meets `settings`, minus
/// the `(card id, foil)` pairs in `cooling` (notified inside the window already, either way),
/// biggest `|%|` first.
pub(crate) fn pick(
    holdings: &[Holding],
    movers: &Movers,
    settings: &MoveSettings,
    cooling: &HashSet<(i32, bool)>,
) -> Vec<MoveRow> {
    let mut picked = Vec::new();
    let mut seen: HashSet<(i32, bool)> = HashSet::new();
    for holding in holdings {
        for (foil, held) in [
            (false, holding.quantity > 0),
            (true, holding.foil_quantity > 0),
        ] {
            if !held || cooling.contains(&(holding.card_id, foil)) {
                continue;
            }
            let Some(row) = movers.get(holding.card_id, foil) else {
                continue;
            };
            if row.meets(settings) && seen.insert((row.card_id, row.foil)) {
                picked.push(row);
            }
        }
    }
    picked.sort_by(biggest_first);
    picked
}

/// What a digest line names a card by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CardLabel {
    pub(crate) name: String,
    pub(crate) set_code: String,
    pub(crate) collector_number: String,
    /// The provider id the card page is keyed by.
    pub(crate) external_id: String,
}

/// `+50%` / `-25%`, rounded to a whole percent.
fn pct_label(row: &MoveRow) -> String {
    format!("{:+.0}%", row.pct())
}

/// `Name (SET #123, foil) $1.00 → $1.50 (+50%)`; an unnamed card (gone from the catalog since
/// the capture) reads as "A card you own".
fn line(row: &MoveRow, label: Option<&CardLabel>) -> String {
    let price = format!(
        "${} → ${} ({})",
        format_cents(i128::from(row.prev)),
        format_cents(i128::from(row.now)),
        pct_label(row)
    );
    let finish = if row.foil { ", foil" } else { "" };
    match label {
        Some(label) => {
            let name: String = if label.name.chars().count() > NAME_CHARS {
                let mut cut: String = label.name.chars().take(NAME_CHARS - 1).collect();
                cut.push('…');
                cut
            } else {
                label.name.clone()
            };
            format!(
                "{name} ({} #{}{finish}) {price}",
                label.set_code.to_uppercase(),
                label.collector_number
            )
        }
        None => format!(
            "A card you own{} {price}",
            if row.foil { " (foil)" } else { "" }
        ),
    }
}

/// `7 days` / `1 day`.
fn window_label(days: i32) -> String {
    if days == 1 {
        "1 day".to_string()
    } else {
        format!("{days} days")
    }
}

/// The verb a subscriber's direction reads as.
fn verb(direction: MoveDirection) -> &'static str {
    match direction {
        MoveDirection::Up => "rose",
        MoveDirection::Down => "fell",
        MoveDirection::Both => "moved",
    }
}

/// The one message a pass sends a subscriber for one game. `movers` is [`pick`]'s order
/// (non-empty); `labels` names the ones a message shows. One **card** (one row, or both of its
/// finishes) → about that card, a line per finish, linked to its page; several cards → a title
/// counting distinct cards and up to [`DIGEST_LINES`] finish lines (biggest `|%|` first, cut
/// sooner if the body would pass [`BODY_BUDGET`]) then "…and N more", linked to the collection.
pub(crate) fn digest(
    game: &str,
    movers: &[MoveRow],
    labels: &HashMap<i32, CardLabel>,
    settings: &MoveSettings,
    public_site_url: &str,
) -> AlertNotification {
    let base = public_site_url.trim_end_matches('/');
    let window = window_label(settings.window_days);
    let collection_url = format!("{base}/collection/{game}");

    let first = &movers[0];
    if movers.iter().all(|row| row.card_id == first.card_id) {
        // One card — a single finish, or both of its finishes (biggest first, which the title
        // quotes).
        let label = labels.get(&first.card_id);
        let (arrow, moved) = if movers.iter().all(|row| row.change() > 0) {
            ("📈", "rose")
        } else if movers.iter().all(|row| row.change() < 0) {
            ("📉", "fell")
        } else {
            ("📊", "moved")
        };
        let name = label.map_or("A card you own", |label| label.name.as_str());
        let lines: Vec<String> = movers.iter().map(|row| line(row, label)).collect();
        let body = if let [only] = lines.as_slice() {
            format!("{arrow} A card you own {moved} over {window}: {only}")
        } else {
            format!(
                "{arrow} A card you own {moved} over {window}:\n{}",
                lines.join("\n")
            )
        };
        return AlertNotification {
            title: format!("{name} {moved} {:.0}% ({window})", first.pct().abs()),
            body,
            url: Some(label.map_or(collection_url, |label| {
                format!("{base}/cards/{game}/cards/{}", label.external_id)
            })),
        };
    }

    // The headline counts cards; the lines (and "…and N more") are per finish.
    let cards = movers
        .iter()
        .map(|row| row.card_id)
        .collect::<HashSet<_>>()
        .len();
    let total = movers.len();
    let title = format!(
        "{cards} cards you own {} {}%+ ({window})",
        verb(settings.direction),
        settings.percent
    );
    let mut body = format!(
        "📊 {cards} cards you own {} {}% or more over {window}:",
        verb(settings.direction),
        settings.percent
    );
    let mut listed = 0;
    for row in movers.iter().take(DIGEST_LINES) {
        let next = line(row, labels.get(&row.card_id));
        // Leave room for the "…and N more" line whatever is left unlisted.
        let tail = format!("\n…and {} more", total - listed - 1);
        if body.chars().count() + 1 + next.chars().count() + tail.chars().count() > BODY_BUDGET {
            break;
        }
        body.push('\n');
        body.push_str(&next);
        listed += 1;
    }
    if listed < total {
        body.push_str(&format!("\n…and {} more", total - listed));
    }
    AlertNotification {
        title,
        body,
        url: Some(collection_url),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handlers::catalog::trends::slices::parse_day;

    fn settings(percent: i32, direction: MoveDirection, min_cents: i64) -> MoveSettings {
        MoveSettings {
            percent,
            window_days: 7,
            min_cents,
            direction,
        }
    }

    fn row(card_id: i32, foil: bool, prev: Cents, now: Cents) -> MoveRow {
        MoveRow {
            card_id,
            foil,
            prev,
            now,
        }
    }

    fn slice(id: i32, usd: Option<i32>, foil: Option<i32>) -> SliceRow {
        SliceRow { id, usd, foil }
    }

    fn movers(rows: Vec<MoveRow>) -> Movers {
        let mut rows = rows;
        rows.sort_unstable_by_key(|row| (row.card_id, row.foil));
        Movers { rows }
    }

    #[test]
    fn the_threshold_is_inclusive_and_exact() {
        let up = settings(25, MoveDirection::Up, 0);
        // Exactly 25%: counts.
        assert!(row(1, false, 400, 500).meets(&up));
        // One cent short of 25%: doesn't.
        assert!(!row(1, false, 400, 499).meets(&up));
        // Exactly 25% down, for a down subscriber.
        assert!(row(1, false, 400, 300).meets(&settings(25, MoveDirection::Down, 0)));
        assert!(!row(1, false, 400, 301).meets(&settings(25, MoveDirection::Down, 0)));
    }

    #[test]
    fn direction_filters_the_sign() {
        let rise = row(1, false, 100, 200);
        let fall = row(1, false, 200, 100);
        assert!(rise.meets(&settings(25, MoveDirection::Up, 0)));
        assert!(!fall.meets(&settings(25, MoveDirection::Up, 0)));
        assert!(fall.meets(&settings(25, MoveDirection::Down, 0)));
        assert!(!rise.meets(&settings(25, MoveDirection::Down, 0)));
        assert!(rise.meets(&settings(25, MoveDirection::Both, 0)));
        assert!(fall.meets(&settings(25, MoveDirection::Both, 0)));
    }

    #[test]
    fn the_floor_reads_the_higher_price() {
        let both = |min| settings(25, MoveDirection::Both, min);
        // $0.80 → $1.00 reaches a $1 floor at its latest price …
        assert!(row(1, false, 80, 100).meets(&both(100)));
        // … $10 → $2 reaches a $5 floor at its baseline …
        assert!(row(1, false, 1_000, 200).meets(&both(500)));
        // … $0.50 → $0.99 never does.
        assert!(!row(1, false, 50, 99).meets(&both(100)));
    }

    #[test]
    fn the_shared_map_keeps_both_finishes_at_or_over_five_percent() {
        let prev = [
            slice(1, Some(100), Some(1_000)),
            slice(2, Some(100), None),
            slice(3, Some(1_000), Some(2_000)),
        ];
        let now = [
            slice(1, Some(105), Some(1_049)), // regular +5% (kept), foil +4.9% (dropped)
            slice(2, Some(104), None),        // +4%: dropped
            slice(3, Some(500), Some(4_000)), // both kept
        ];
        let map = Movers::from_slices(&prev, &now, &ReleaseDays::EMPTY, 0);
        assert_eq!(map.len(), 3);
        assert_eq!(map.get(1, false), Some(row(1, false, 100, 105)));
        assert_eq!(map.get(1, true), None);
        assert_eq!(map.get(3, true), Some(row(3, true, 2_000, 4_000)));
    }

    #[test]
    fn the_trends_guards_apply_where_pairs_form() {
        let baseline = parse_day(Some("2026-01-01")).unwrap();
        let after = parse_day(Some("2026-01-05")).unwrap();
        // Card 1 released after the baseline (preorder pricing); card 2's regular pair is an
        // implausible glitch ($0.03 → $50), its foil pair real; card 3 is compared.
        let releases = ReleaseDays::from_rows([(1, after), (3, baseline)]);
        let prev = [
            slice(1, Some(100), None),
            slice(2, Some(3), Some(1_000)),
            slice(3, Some(100), None),
        ];
        let now = [
            slice(1, Some(500), None),
            slice(2, Some(5_000), Some(2_000)),
            slice(3, Some(200), None),
        ];
        let map = Movers::from_slices(&prev, &now, &releases, baseline);
        assert_eq!(map.get(1, false), None, "released after the baseline");
        assert_eq!(map.get(2, false), None, "implausible pair");
        assert_eq!(map.get(2, true), Some(row(2, true, 1_000, 2_000)));
        assert_eq!(map.get(3, false), Some(row(3, false, 100, 200)));
    }

    #[test]
    fn only_held_finishes_are_candidates_and_cooldown_removes_them() {
        let map = movers(vec![
            row(1, false, 100, 200),
            row(1, true, 1_000, 3_000),
            row(2, false, 100, 300),
            row(3, false, 100, 150),
        ]);
        let holdings = [
            // Regular only: its foil move isn't the user's news.
            Holding {
                card_id: 1,
                quantity: 2,
                foil_quantity: 0,
            },
            // Foil only: its regular move isn't either.
            Holding {
                card_id: 2,
                quantity: 0,
                foil_quantity: 1,
            },
            Holding {
                card_id: 3,
                quantity: 1,
                foil_quantity: 0,
            },
        ];
        let up = settings(25, MoveDirection::Up, 0);
        let picked = pick(&holdings, &map, &up, &HashSet::new());
        assert_eq!(
            picked,
            vec![row(1, false, 100, 200), row(3, false, 100, 150)],
            "biggest move first"
        );

        let cooling = HashSet::from([(1, false)]);
        assert_eq!(
            pick(&holdings, &map, &up, &cooling),
            vec![row(3, false, 100, 150)]
        );

        // Both finishes held: both are candidates; the foil tripled, so it leads.
        let both_held = [Holding {
            card_id: 1,
            quantity: 1,
            foil_quantity: 1,
        }];
        assert_eq!(
            pick(&both_held, &map, &up, &HashSet::new()),
            vec![row(1, true, 1_000, 3_000), row(1, false, 100, 200)]
        );
    }

    fn label(id: i32, name: &str) -> (i32, CardLabel) {
        (
            id,
            CardLabel {
                name: name.to_string(),
                set_code: "abc".to_string(),
                collector_number: id.to_string(),
                external_id: format!("ext-{id}"),
            },
        )
    }

    #[test]
    fn one_mover_is_about_that_card_and_links_its_page() {
        let labels = HashMap::from([label(7, "Sol Ring")]);
        let note = digest(
            "mtg",
            &[row(7, true, 100, 150)],
            &labels,
            &settings(25, MoveDirection::Up, 100),
            "https://x.test/",
        );
        assert_eq!(note.title, "Sol Ring rose 50% (7 days)");
        assert!(
            note.body
                .contains("Sol Ring (ABC #7, foil) $1.00 → $1.50 (+50%)"),
            "{}",
            note.body
        );
        assert_eq!(
            note.url.as_deref(),
            Some("https://x.test/cards/mtg/cards/ext-7")
        );
    }

    #[test]
    fn one_card_in_both_finishes_is_still_about_that_card() {
        let labels = HashMap::from([label(7, "Sol Ring")]);
        // `pick`'s order: the foil's +200% before the regular's +30%.
        let rows = [row(7, true, 1_000, 3_000), row(7, false, 100, 130)];
        let note = digest(
            "mtg",
            &rows,
            &labels,
            &settings(25, MoveDirection::Up, 100),
            "https://x.test",
        );
        assert_eq!(note.title, "Sol Ring rose 200% (7 days)");
        assert!(!note.body.contains("2 cards"), "{}", note.body);
        let lines: Vec<&str> = note.body.lines().collect();
        assert_eq!(
            lines.len(),
            3,
            "a heading and a line per finish: {}",
            note.body
        );
        assert_eq!(lines[0], "📈 A card you own rose over 7 days:");
        assert_eq!(lines[1], "Sol Ring (ABC #7, foil) $10.00 → $30.00 (+200%)");
        assert_eq!(lines[2], "Sol Ring (ABC #7) $1.00 → $1.30 (+30%)");
        assert_eq!(
            note.url.as_deref(),
            Some("https://x.test/cards/mtg/cards/ext-7")
        );

        // Its finishes going opposite ways "moved".
        let mixed = [row(7, true, 1_000, 3_000), row(7, false, 200, 100)];
        let note = digest(
            "mtg",
            &mixed,
            &labels,
            &settings(25, MoveDirection::Both, 100),
            "https://x.test",
        );
        assert_eq!(note.title, "Sol Ring moved 200% (7 days)");
    }

    #[test]
    fn the_headline_counts_cards_not_finishes() {
        let labels = HashMap::from([label(7, "Sol Ring"), label(8, "Mox")]);
        let rows = [
            row(7, true, 1_000, 3_000),
            row(8, false, 100, 150),
            row(7, false, 100, 130),
        ];
        let note = digest(
            "mtg",
            &rows,
            &labels,
            &settings(25, MoveDirection::Up, 100),
            "https://x.test",
        );
        assert_eq!(note.title, "2 cards you own rose 25%+ (7 days)");
        assert!(note.body.starts_with("📊 2 cards you own rose 25% or more"));
        assert_eq!(
            note.body.lines().count(),
            1 + 3,
            "every finish still listed"
        );
        assert_eq!(note.url.as_deref(), Some("https://x.test/collection/mtg"));
    }

    #[test]
    fn several_movers_are_one_capped_digest_linking_the_collection() {
        let rows: Vec<MoveRow> = (1..=13)
            .map(|id| row(id, false, 100, 100 + 10 * id as i64))
            .collect();
        let mut rows = rows;
        rows.sort_by(biggest_first);
        let labels: HashMap<_, _> = (1..=13)
            .map(|id| label(id, &format!("Card {id}")))
            .collect();
        let note = digest(
            "mtg",
            &rows,
            &labels,
            &settings(25, MoveDirection::Both, 100),
            "https://x.test",
        );
        assert_eq!(note.title, "13 cards you own moved 25%+ (7 days)");
        assert_eq!(note.url.as_deref(), Some("https://x.test/collection/mtg"));
        let lines: Vec<&str> = note.body.lines().collect();
        assert_eq!(lines.len(), 1 + DIGEST_LINES + 1, "{}", note.body);
        assert!(lines[1].starts_with("Card 13 (ABC #13)"), "biggest first");
        assert!(lines[1].ends_with("$1.00 → $2.30 (+130%)"), "{}", lines[1]);
        assert_eq!(*lines.last().unwrap(), "…and 3 more");
    }

    #[test]
    fn a_digest_of_long_names_stays_under_discords_limit() {
        let long = "X".repeat(500);
        let rows: Vec<MoveRow> = (1..=40).map(|id| row(id, true, 100, 1_000)).collect();
        let labels: HashMap<_, _> = (1..=40).map(|id| label(id, &long)).collect();
        let note = digest(
            "mtg",
            &rows,
            &labels,
            &settings(5, MoveDirection::Up, 0),
            &format!("https://{}.test", "a".repeat(200)),
        );
        assert!(
            note.body.chars().count() <= BODY_BUDGET,
            "{}",
            note.body.len()
        );
        assert!(note.text().chars().count() < 2_000);
        assert!(note.body.ends_with("more"), "the rest is counted");
        assert!(note.body.contains('…'), "names are cut");
    }

    #[test]
    fn an_unnamed_card_still_reads() {
        let note = digest(
            "mtg",
            &[row(9, false, 200, 100)],
            &HashMap::new(),
            &settings(25, MoveDirection::Down, 0),
            "https://x.test",
        );
        assert_eq!(note.title, "A card you own fell 50% (7 days)");
        assert_eq!(note.url.as_deref(), Some("https://x.test/collection/mtg"));
    }
}
