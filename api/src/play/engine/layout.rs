//! The battlefield auto-layout: where a card lands when it arrives on a battlefield without a
//! position (`move_card` / `move_library_card` to the battlefield with neither `x` nor `y`,
//! `take_control` and `create_token` with neither).
//!
//! A position-less play used to land on the board's centre, so an assistant playing over MCP
//! (which never knows where anything is drawn) piled every card onto one spot. Instead the
//! board is read as a real table is laid out: four **rows by card type**, front (top, toward
//! the opponents) to back (bottom, beside the hand) — creatures, then enchantments /
//! planeswalkers / battles / anything else, then artifacts, then lands — and a card goes
//! into the **first free slot** of its row, left to right. Free means nothing of this seat's
//! sits there now, so a card the player dragged somewhere is respected and a gap left by a
//! card that left is refilled. A full row overflows into a few deterministic layers (half a
//! step across with a small nudge, then a further cascade); only once those are all taken
//! does the least-crowded candidate get reused. Deterministic, no RNG, bounded by
//! `candidates × cards`.
//!
//! **Hidden information.** The row is read off the card's *visible* face. A card going onto
//! the battlefield face down always takes the creature row — a face-down permanent is a 2/2
//! creature — because filing it by its real type would tell every viewer whether a morph is
//! a land. The view hides a face-down card's identity; this file must not hand it back
//! through a position.
//!
//! Pure: knows nothing but a [`RoomState`]. Positions are the wire's fractions of the
//! controller's battlefield (0..=1, the card's **centre**, y = 0 the top).

use crate::play::engine::table::seat_pos;
use crate::play::types::{CardDef, CardId, RoomState, SeatId, Zone};

// ---------- Geometry ----------
//
// Measured in the running app (`PlayBattlefield.vue`: a card is `9.5%` of the board's width,
// aspect 61:85, centre-anchored, the board `overflow-hidden`; a tapped card is `rotate-90` in
// place, so ≈ 13% of the width wide). The interactive board measured 840×515 px at a 1440×900
// desktop (aspect 1.63: an untapped card ≈ 22% of the board's height), 1320×695 at 1920×1080
// (1.90: ≈ 25%), 680×335 at 1280×720 (2.03: ≈ 27%), and 382×538 at a 390×844 phone in the
// compact arrangement (0.71: ≈ 9%). Rows 0.23 apart hold whole cards up to ~1.7 and overlap
// beyond; a lower row paints over the one above it (`battlefieldLayout` orders equal-depth
// cards by `y`), so every card's title bar — its top edge — stays visible. The first and last
// rows keep a card of ≈ 30% of the height (aspect ≈ 2.3) inside the board; a shorter, wider
// board (1366×680: 766×295, aspect 2.59) would put the top row's top edge off the board, and
// `PlayBattlefield.vue` clamps every card's drawn box inside the board (render only). The
// opponent boards are proportioned for these rows (`PlayOpponentBoard.vue`): the desktop strip
// is 2.2:1 with 9.5% cards (398×181 px, a card ≈ 29% of the height), the phone sheet's is
// square with 14% cards (348×348, ≈ 20%).

/// The rows' centres, front to back: creatures, other permanents, artifacts, lands.
pub(super) const ROW_Y: [f32; 4] = [0.15, 0.38, 0.61, 0.84];
/// The first slot's centre: far enough in that a tapped card (rotated, ≈ 13% of the board's
/// width) is not cut off by the board's left edge.
pub(super) const FIRST_X: f32 = 0.07;
/// The distance between neighbouring slots: a card's width (9.5%) plus a gutter.
pub(super) const STEP_X: f32 = 0.115;
/// Slots per row: `FIRST_X + (SLOTS - 1) × STEP_X` is the last centre (0.875 + a tapped
/// card's half-width, ≈ 0.94, stays inside the board's right edge).
pub(super) const SLOTS: usize = 8;
/// How far each overflow layer is nudged down a row (up, for the rows below the middle).
pub(super) const NUDGE_Y: f32 = 0.05;
/// Overflow layers after the row itself: half a step across with a nudge, then the grid
/// again nudged twice, then half a step nudged three times.
pub(super) const LAYERS: usize = 4;
/// How near a row's slot (vertically) a card must sit to take it: a little under half the
/// gap between two rows, so a card between rows takes at most one.
const ROW_HALF: f32 = 0.11;
/// How near a slot (horizontally) a card must sit to take it, as a share of [`STEP_X`]: a
/// little under half, so the half-step overflow layer never blocks the row's own slots.
const SLOT_SHARE: f32 = 0.45;

/// The battlefield row a card is filed into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Row {
    /// Creatures, and every face-down permanent.
    Creatures = 0,
    /// Enchantments, planeswalkers, battles, and anything with an unknown type line.
    Other = 1,
    Artifacts = 2,
    Lands = 3,
}

/// The row for a card arriving with `face_index` up and `face_down` as given. Face down
/// always answers [`Row::Creatures`] (see the module docs: the type is hidden).
pub(crate) fn row_for(def: &CardDef, face_index: u8, face_down: bool) -> Row {
    if face_down {
        return Row::Creatures;
    }
    let face = def
        .faces
        .get(usize::from(face_index))
        .or_else(|| def.faces.first());
    row_of_type_line(face.and_then(|f| f.type_line.as_deref()))
}

/// Classify a type line by its card types (the part before the em dash), whole words, case
/// folded: Creature beats Land beats Artifact beats the rest, so an "Artifact Creature" and a
/// "Land Creature" are creatures, an "Artifact Land" a land and an "Enchantment Artifact" an
/// artifact. No type line, or none of those words, is [`Row::Other`].
pub(crate) fn row_of_type_line(type_line: Option<&str>) -> Row {
    let Some(line) = type_line else {
        return Row::Other;
    };
    // The card types sit before the subtypes' dash; a typed-in token may use a plain hyphen,
    // and a combined double-faced line keeps its front before the `//`.
    let types = line.split(['—', '-', '/']).next().unwrap_or_default();
    let has = |word: &str| {
        types
            .split(|c: char| !c.is_alphabetic())
            .any(|w| w.eq_ignore_ascii_case(word))
    };
    if has("creature") {
        Row::Creatures
    } else if has("land") {
        Row::Lands
    } else if has("artifact") {
        Row::Artifacts
    } else {
        Row::Other
    }
}

/// One place a card may go, and how wide an area around it counts as taken.
#[derive(Clone, Copy, Debug)]
struct Candidate {
    x: f32,
    y: f32,
    half_w: f32,
    half_h: f32,
}

/// Every candidate of a row in the order they are tried: the row's own slots left to right,
/// then each overflow layer. The row itself claims half a step × half a row around a slot
/// (a card dragged roughly there fills it); an overflow slot only a quarter step × half a
/// nudge, so the row's cards half a step away do not block it.
fn candidates(row: Row) -> impl Iterator<Item = Candidate> {
    let base = ROW_Y[row as usize];
    // Nudge toward the board's middle so the layers never leave it.
    let toward_middle = if base < 0.5 { 1.0 } else { -1.0 };
    (0..LAYERS).flat_map(move |layer| {
        let offset = if layer % 2 == 1 { STEP_X / 2.0 } else { 0.0 };
        // A half-step layer has one slot fewer, so its last one stays on the board.
        let slots = if layer % 2 == 1 { SLOTS - 1 } else { SLOTS };
        let y = base + toward_middle * NUDGE_Y * layer as f32;
        let (half_w, half_h) = if layer == 0 {
            (STEP_X * SLOT_SHARE, ROW_HALF)
        } else {
            (STEP_X / 4.0, NUDGE_Y / 2.0)
        };
        (0..slots).map(move |i| Candidate {
            x: FIRST_X + offset + STEP_X * i as f32,
            y,
            half_w,
            half_h,
        })
    })
}

/// The first free slot of `row` on `seat`'s battlefield, ignoring `exclude` (the card being
/// placed, which may still be listed there). A card attached to another sits at its host's
/// position on screen, so it occupies nothing. When every candidate is taken, the one with
/// the fewest cards on it (the first, on a tie) — never an unbounded search.
pub(crate) fn auto_slot(
    state: &RoomState,
    seat: SeatId,
    row: Row,
    exclude: Option<CardId>,
) -> (f32, f32) {
    let occupied: Vec<(f32, f32)> = seat_pos(state, seat)
        .map(|pos| {
            state.seats[pos]
                .battlefield
                .iter()
                .filter(|id| Some(**id) != exclude)
                .filter_map(|id| state.cards.get(id))
                .filter(|c| {
                    c.zone == Zone::Battlefield && c.controller == seat && c.attached_to.is_none()
                })
                .map(|c| (c.x, c.y))
                .collect()
        })
        .unwrap_or_default();
    let mut best: Option<(usize, Candidate)> = None;
    for slot in candidates(row) {
        let crowd = occupied
            .iter()
            .filter(|(x, y)| (x - slot.x).abs() < slot.half_w && (y - slot.y).abs() < slot.half_h)
            .count();
        if crowd == 0 {
            return (slot.x, slot.y);
        }
        if best.is_none_or(|(fewest, _)| crowd < fewest) {
            best = Some((crowd, slot));
        }
    }
    best.map_or((FIRST_X, ROW_Y[row as usize]), |(_, slot)| (slot.x, slot.y))
}
