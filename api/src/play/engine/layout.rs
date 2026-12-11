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
// place, so [`TAPPED_W`] ≈ 13.2% of the width wide). The interactive board measured 840×515 px
// at a 1440×900 desktop (aspect 1.63: an untapped card ≈ 22% of the board's height), 1320×695
// at 1920×1080 (1.90: ≈ 25%), 680×335 at 1280×720 (2.03: ≈ 27%), and 382×538 at a 390×844
// phone in the compact arrangement (0.71: ≈ 9%). Rows 0.23 apart hold whole cards up to an
// aspect of ~1.7 and overlap beyond; a lower card paints over a higher one (`battlefieldLayout`
// folds `y` into the z-index), so every card's title bar — its top edge — stays visible. The
// first and last rows keep a card of ≈ 30% of the height (aspect ≈ 2.3) inside the board, and
// `PlayBattlefield.vue` clamps every card's drawn box inside the board anyway (render only).
// The opponent boards are proportioned for these rows (`PlayOpponentBoard.vue`): the desktop
// strip is 2.2:1 with 9.5% cards (398×181 px, a card ≈ 29% of the height), the phone sheet's
// is square with 12% cards (so even there an untapped card is narrower than the pitch).
//
// Overflow: a full row spills into layers nudged toward the board's middle — half a step
// across, then the grid again, alternately. The two outer rows have room for four layers in
// their gap; the two middle rows share theirs, so they get three each and their cascades stop
// [`NUDGE_Y`] × 1.75 apart instead of interleaving (pinned by tests).

/// The rows' centres, front to back: creatures, other permanents, artifacts, lands.
pub(super) const ROW_Y: [f32; 4] = [0.15, 0.38, 0.61, 0.84];
/// An untapped card's width, as a share of the board's width (`PlayBattlefield.vue`'s
/// `cardWidth`).
pub(super) const CARD_W: f32 = 0.095;
/// A tapped card's width: the untapped card's height, `CARD_W × 85 / 61`.
pub(super) const TAPPED_W: f32 = CARD_W * 85.0 / 61.0;
/// The first slot's centre: far enough in that a tapped card ([`TAPPED_W`] / 2 ≈ 0.066 either
/// side) is not cut off by the board's left edge.
pub(super) const FIRST_X: f32 = 0.07;
/// The distance between neighbouring slots: wider than a *tapped* card, so two tapped
/// neighbours (lands, every turn) never cover each other's name.
pub(super) const STEP_X: f32 = 0.135;
/// Slots per row: `FIRST_X + (SLOTS - 1) × STEP_X` = 0.88 is the last centre, and 0.88 + a
/// tapped card's half-width (≈ 0.946) stays inside the board's right edge.
pub(super) const SLOTS: usize = 7;
/// How far each overflow layer is nudged from the row (down for the rows above the middle,
/// up for the rows below it).
pub(super) const NUDGE_Y: f32 = 0.04;
/// How near a row's slot (vertically) a card must sit to take it: under half the gap between
/// rows (so a card between rows takes at most one) and under `2 × NUDGE_Y` (so the row's own
/// same-column overflow layer never blocks it — a freed slot is refilled).
const ROW_HALF: f32 = 0.075;
/// How near a slot (horizontally) a card must sit to take it, as a share of [`STEP_X`]: under
/// half, so the half-step overflow layer never blocks the row's own slots.
const SLOT_SHARE: f32 = 0.45;
/// How near an overflow slot (vertically) a card must sit to take it: just under one nudge,
/// so a card of a neighbouring row's cascade a nudge or less away blocks it (no two cards
/// almost on top of each other) while the same row's same-column layers, two nudges apart,
/// don't.
const OVERFLOW_HALF: f32 = NUDGE_Y * 0.875;

// The geometry's promises, checked at compile time: neighbours clear each other even both
// tapped, and the first and last slot keep a tapped card's whole width on the board.
const _: () = assert!(STEP_X > CARD_W && STEP_X >= TAPPED_W);
const _: () = assert!(FIRST_X - TAPPED_W / 2.0 >= 0.0);
const _: () = assert!(FIRST_X + STEP_X * (SLOTS - 1) as f32 + TAPPED_W / 2.0 <= 1.0);
// A freed row slot is refilled: the row's own same-column overflow layer (two nudges off)
// and its half-step layer sit outside the slot's window.
const _: () = assert!(ROW_HALF < 2.0 * NUDGE_Y && STEP_X / 2.0 > STEP_X * SLOT_SHARE);

/// How many layers a row has in total — layer 0 is the row itself: the outer rows four, the
/// two middle rows (which share the gap between them) three.
pub(super) fn layers(row: Row) -> usize {
    match row {
        Row::Creatures | Row::Lands => 4,
        Row::Other | Row::Artifacts => 3,
    }
}

/// How many distinct candidates a row has before a card has to share one (half-step layers
/// have one slot fewer).
#[cfg(test)]
pub(super) fn capacity(row: Row) -> usize {
    (0..layers(row))
        .map(|layer| if layer % 2 == 1 { SLOTS - 1 } else { SLOTS })
        .sum()
}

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
/// then each overflow layer. The row itself claims just under half a step × [`ROW_HALF`]
/// around a slot (a card dragged roughly there fills it); an overflow slot a quarter step ×
/// [`OVERFLOW_HALF`], so the row's cards half a step away do not block it.
fn candidates(row: Row) -> impl Iterator<Item = Candidate> {
    let base = ROW_Y[row as usize];
    // Nudge toward the board's middle so the layers never leave it.
    let toward_middle = if base < 0.5 { 1.0 } else { -1.0 };
    (0..layers(row)).flat_map(move |layer| {
        let offset = if layer % 2 == 1 { STEP_X / 2.0 } else { 0.0 };
        // A half-step layer has one slot fewer, so its last one stays on the board.
        let slots = if layer % 2 == 1 { SLOTS - 1 } else { SLOTS };
        let y = base + toward_middle * NUDGE_Y * layer as f32;
        let (half_w, half_h) = if layer == 0 {
            (STEP_X * SLOT_SHARE, ROW_HALF)
        } else {
            (STEP_X / 4.0, OVERFLOW_HALF)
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
