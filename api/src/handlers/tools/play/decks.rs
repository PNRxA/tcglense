//! Turning "the deck I want to play" into the cards on the table.
//!
//! Four sources, one answer. One of the caller's own decks, any published precon, a pasted
//! decklist, or a seat of one of the caller's finished drafts all resolve to a
//! `Vec<CardDef>` — name, faces, colours, and the flags the table cares about
//! (`is_commander`, `is_token`, and where a card starts outside the library: `is_companion`,
//! `is_sideboard`). The resolution happens **once**, here, when the deck is loaded into a
//! seat; `engine::start_game` then builds the library from that stored list with no catalog
//! query on the path, which is what keeps starting a four-player game a pure in-memory
//! operation.
//!
//! The four sources differ only in where each card starts (a [`Slot`]), and each reads it
//! off the structure the rest of the app already uses rather than inventing a rule:
//!
//! - a **deck** splits by section name through [`slot_of_section`] — [`deck_zone`] (the same
//!   function the deck analysis reads a commander off, so a deck that shows a commander on its
//!   page seats one here) plus [`is_companion_section_name`] for the companion that
//!   `deck_zone` files beside the sideboard — after its `is_maybeboard` **column** has dropped
//!   the maybeboard (whatever that section is called);
//! - a **precon** splits by `precon_deck_cards.board`, the column the ingest folds upstream's
//!   boards into (`commander` -> command zone, `side` -> sideboard); MTGJSON has no companion
//!   board, so a precon never seats a companion;
//! - a **text list** splits by the section headers the shared `deck_import` text grammar
//!   already parses, so the exact list you'd paste into a deck import behaves the same here
//!   (`Commander`, `Sideboard`, `Companion`; `Maybeboard` dropped by name);
//! - a **draft seat** splits by the draft's own auto-build (`draft::auto_build`, resolved by
//!   `tools::draft::deck::draft_seat_deck_for`): its spells and basics in the library, the
//!   rest of the seat's picks in the sideboard — a limited pool's sideboard. Never a commander
//!   or a companion.
//!
//! Outside Commander there is no command zone for a *commander*, so that split is simply not
//! applied — a `constructed` room shuffles the commander section into the library like any
//! other card. A companion starts in the command zone in every format (it exists in every
//! format, and a companion is played from there), and a sideboard in the hidden sideboard zone.
//!
//! A maybeboard is skipped **before** anything else is decided about it: its cards are not
//! counted, not resolved, and a name in it that the catalog doesn't know is not an error — a
//! maybeboard is a shortlist of cards you are *not* sitting down with, and a list that carries
//! one must still load. A sideboard and a companion *are* brought to the table, so they are
//! resolved, counted against the cap, and an unknown name there fails the load like any other.
//!
//! Unresolved names are a **422 listing them**, never a silently shorter deck: sitting down
//! with 97 of your 100 cards and finding out mid-game is worse than being told now.
//!
//! The cap is counted from the **quantities** of everything the seat brings (deck, command
//! zone, companion and sideboard together), before a single [`CardDef`] is built: a pasted
//! `9999x Island` must be refused by arithmetic, not by first allocating what it asked for.

use std::collections::HashMap;

use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};

use crate::collection_import::{Provider, reconcile::resolve_newest_printing_by_name};
use crate::deck_import::{DeckImportFileFormat, parse_file};
use crate::entities::precon_deck_card::PreconBoard;
use crate::entities::prelude::{Card, DeckCard, DeckSection, PreconDeckCard};
use crate::entities::{
    card, deck_card, deck_section, play_room, play_seat, precon_deck_card, user,
};
use crate::error::AppError;
use crate::handlers::decks::{
    DeckZone, deck_zone, is_companion_section_name, is_maybeboard_section_name, load_deck,
};
use crate::handlers::precons::load_precon;
use crate::handlers::shared::dto::stored_faces;
use crate::handlers::tools::draft::deck::draft_seat_deck_for;
use crate::play::types::{CardDef, CardFace, FORMAT_COMMANDER, MAX_DECK_CARDS};
use crate::state::AppState;

use super::LoadDeckRequest;

/// How many unresolved names a 422 names before it stops (the rest are counted).
const UNRESOLVED_SAMPLE: usize = 10;

/// A resolved decklist, ready to be stored on a seat.
pub(crate) struct ResolvedDeck {
    /// `deck` / `precon` / `text` / `draft` — what `play_seats.deck_source` records.
    pub source: &'static str,
    /// The deck id, precon slug or `<draft id>:<seat>` it came from; `None` for a pasted list.
    pub deck_ref: Option<String>,
    pub name: String,
    pub cards: Vec<CardDef>,
}

/// Resolve a [`LoadDeckRequest`] against the catalog.
pub(crate) async fn resolve_deck(
    state: &AppState,
    game: &str,
    room: &play_room::Model,
    seat: &play_seat::Model,
    user: Option<&user::Model>,
    request: LoadDeckRequest,
) -> Result<ResolvedDeck, AppError> {
    // Only a Commander table has a command zone; everywhere else the "commander" section is
    // just another pile of cards, so the flag is never set and `start_game` shuffles them in.
    let uses_command_zone = room.format == FORMAT_COMMANDER;

    let resolved = match request {
        LoadDeckRequest::Deck { deck_id } => {
            resolve_own_deck(state, game, seat, user, deck_id, uses_command_zone).await?
        }
        LoadDeckRequest::Precon { slug } => {
            resolve_precon(state, game, &slug, uses_command_zone).await?
        }
        LoadDeckRequest::Text { text } => {
            resolve_text(state, game, &text, uses_command_zone).await?
        }
        LoadDeckRequest::Draft {
            session_id,
            seat: draft_seat,
        } => resolve_draft(state, game, seat, user, session_id, draft_seat).await?,
    };

    // The cap itself is enforced inside `materialise`, on the summed quantities, so nothing
    // oversized is ever built; this is only the "there is nothing to play with" half — and a
    // list that is only a sideboard (or a companion) has nothing to play with either.
    if !resolved
        .cards
        .iter()
        .any(|card| !card.is_sideboard && !card.is_companion)
    {
        return Err(AppError::Validation(
            "that deck has no cards to play with".to_string(),
        ));
    }
    Ok(resolved)
}

/// One of the caller's own decks. The seat must be a signed-in one **and** the session must
/// be that same account: a guest seat has no "my decks", and borrowing someone else's seat id
/// must not let you read their library. An **assistant seat** counts as its account's
/// (`assistant_user_id`): the assistant plays one of the decks of the user it plays for.
async fn resolve_own_deck(
    state: &AppState,
    game: &str,
    seat: &play_seat::Model,
    user: Option<&user::Model>,
    deck_id: i32,
    uses_command_zone: bool,
) -> Result<ResolvedDeck, AppError> {
    let user = user
        .ok_or_else(|| AppError::Validation("sign in to play one of your own decks".to_string()))?;
    if seat.user_id != Some(user.id) && seat.assistant_user_id != Some(user.id) {
        // Same call `load_deck` makes for a foreign deck: a 404, never a 403.
        return Err(AppError::NotFound("deck not found".to_string()));
    }
    // `load_deck` is the ownership gate — a deck that isn't the caller's is a 404.
    let deck = load_deck(state, user.id, game, deck_id).await?;

    let sections: HashMap<i32, deck_section::Model> = DeckSection::find()
        .filter(deck_section::Column::DeckId.eq(deck.id))
        .all(&state.db)
        .await?
        .into_iter()
        .map(|section| (section.id, section))
        .collect();

    let rows: Vec<(deck_card::Model, Option<card::Model>)> = DeckCard::find()
        .find_also_related(Card)
        .filter(deck_card::Column::DeckId.eq(deck.id))
        .order_by_asc(deck_card::Column::SectionId)
        .order_by_asc(deck_card::Column::Id)
        .all(&state.db)
        .await?;

    let mut counted: Vec<CountedRow<'_>> = Vec::new();
    for (row, card) in &rows {
        let Some(card) = card else { continue };
        let Some(section) = sections.get(&row.section_id) else {
            continue;
        };
        // A maybeboard is a shortlist, not part of the deck — and the column says so, whatever
        // the section is called (a flagged section named "Sideboard" stays out too).
        if section.is_maybeboard {
            continue;
        }
        // Both finishes of a printing are the same card at a manual table.
        let copies = row.quantity.saturating_add(row.foil_quantity);
        counted.push(CountedRow {
            card,
            slot: slot_of_section(&section.name, uses_command_zone),
            copies: copies_of(copies),
        });
    }
    let cards = materialise(&counted)?;

    Ok(ResolvedDeck {
        source: "deck",
        deck_ref: Some(deck.id.to_string()),
        name: deck.name,
        cards,
    })
}

/// Seat `draft_seat`'s auto-built deck of one of the caller's finished drafts: its spells and
/// basics in the library, the rest of its picks in the sideboard (a limited pool's
/// sideboard). The same seat/account gate as [`resolve_own_deck`] — a draft is the account's
/// — and the draft core's own answers: a foreign/unknown draft is its one not-found, an
/// unfinished one a 409. A basic the catalog lacks is left out rather than failing the load.
async fn resolve_draft(
    state: &AppState,
    game: &str,
    seat: &play_seat::Model,
    user: Option<&user::Model>,
    session_id: i32,
    draft_seat: u32,
) -> Result<ResolvedDeck, AppError> {
    let user =
        user.ok_or_else(|| AppError::Validation("sign in to play one of your drafts".to_string()))?;
    if seat.user_id != Some(user.id) && seat.assistant_user_id != Some(user.id) {
        return Err(AppError::NotFound("draft not found".to_string()));
    }
    let deck = draft_seat_deck_for(state, user.id, game, session_id, draft_seat).await?;

    let ids: Vec<i32> = deck
        .main
        .iter()
        .chain(deck.sideboard.iter())
        .map(|row| row.card_id)
        .collect();
    let cards_by_id: HashMap<i32, card::Model> = Card::find()
        .filter(card::Column::Id.is_in(ids))
        .all(&state.db)
        .await?
        .into_iter()
        .map(|card| (card.id, card))
        .collect();
    let mut counted: Vec<CountedRow<'_>> = Vec::new();
    for (rows, slot) in [(&deck.main, Slot::Main), (&deck.sideboard, Slot::Sideboard)] {
        for row in rows {
            let Some(card) = cards_by_id.get(&row.card_id) else {
                continue;
            };
            counted.push(CountedRow {
                card,
                slot,
                copies: copies_of(row.quantity.saturating_add(row.foil_quantity)),
            });
        }
    }
    let cards = materialise(&counted)?;

    Ok(ResolvedDeck {
        source: "draft",
        deck_ref: Some(format!("{session_id}:{draft_seat}")),
        name: deck.name,
        cards,
    })
}

/// Any published preconstructed deck, by slug.
async fn resolve_precon(
    state: &AppState,
    game: &str,
    slug: &str,
    uses_command_zone: bool,
) -> Result<ResolvedDeck, AppError> {
    let precon = load_precon(state, game, slug).await?;

    let rows: Vec<(precon_deck_card::Model, Option<card::Model>)> = PreconDeckCard::find()
        .find_also_related(Card)
        .filter(precon_deck_card::Column::PreconDeckId.eq(precon.id))
        .order_by_asc(precon_deck_card::Column::Position)
        .order_by_asc(precon_deck_card::Column::Id)
        .all(&state.db)
        .await?;

    let mut counted: Vec<CountedRow<'_>> = Vec::new();
    for (row, card) in &rows {
        let Some(card) = card else { continue };
        // Upstream has no companion board, so a precon's slots are these three.
        let slot = if row.board == PreconBoard::Side.as_str() {
            Slot::Sideboard
        } else if uses_command_zone && row.board == PreconBoard::Commander.as_str() {
            Slot::Commander
        } else {
            Slot::Main
        };
        counted.push(CountedRow {
            card,
            slot,
            copies: copies_of(row.quantity),
        });
    }
    let cards = materialise(&counted)?;

    Ok(ResolvedDeck {
        source: "precon",
        deck_ref: Some(precon.slug),
        name: precon.name,
        cards,
    })
}

/// A pasted decklist, through the shared `deck_import` text grammar — so the exact list a
/// player would paste into a deck import (including its section headers) behaves identically
/// here, rather than meeting a second, subtly different parser.
async fn resolve_text(
    state: &AppState,
    game: &str,
    text: &str,
    uses_command_zone: bool,
) -> Result<ResolvedDeck, AppError> {
    // The provider only picks the *file* dialect; a plain text list is provider-neutral.
    let parsed = parse_file(
        Provider::Moxfield,
        DeckImportFileFormat::Text,
        "Pasted list".to_string(),
        text.as_bytes(),
    )
    .map_err(AppError::from)?;

    if parsed.rows.is_empty() {
        return Err(AppError::Validation(
            "that list has no cards in it".to_string(),
        ));
    }

    // A pasted list has no printing key, so every line resolves by name to the newest
    // printing — the same fallback a name-only deck-import row takes. Only the sections that
    // are actually brought to the table are looked up: a maybeboard name nobody is going to
    // play is neither a catalog query nor, below, an error.
    let names: Vec<String> = parsed
        .rows
        .iter()
        .filter(|row| !is_maybeboard_section_name(&row.section))
        .map(|row| row.card_name.clone())
        .filter(|name| !name.is_empty())
        .collect();
    let by_name = resolve_newest_printing_by_name(&state.db, game, &names)
        .await
        .map_err(AppError::from)?;

    let ids: Vec<i32> = by_name.values().map(|(id, _)| *id).collect();
    let cards_by_id: HashMap<i32, card::Model> = Card::find()
        .filter(card::Column::Id.is_in(ids))
        .all(&state.db)
        .await?
        .into_iter()
        .map(|card| (card.id, card))
        .collect();

    let mut unresolved: Vec<String> = Vec::new();
    let mut counted: Vec<CountedRow<'_>> = Vec::new();
    for row in &parsed.rows {
        // The section decides first: a maybeboard line is not part of what this seat brings,
        // so it is neither counted nor held against the list when the catalog has never heard
        // of it. (The text grammar normalises `Maybeboard` / `Considering` to a header; a stored
        // deck keeps that fact in its `is_maybeboard` column instead.)
        if is_maybeboard_section_name(&row.section) {
            continue;
        }
        let resolved = by_name
            .get(&row.card_name)
            .and_then(|(id, _)| cards_by_id.get(id));
        let Some(card) = resolved else {
            if !unresolved.contains(&row.card_name) {
                unresolved.push(row.card_name.clone());
            }
            continue;
        };
        counted.push(CountedRow {
            card,
            slot: slot_of_section(&row.section, uses_command_zone),
            copies: copies_of(row.quantity),
        });
    }

    if !unresolved.is_empty() {
        let shown = unresolved
            .iter()
            .take(UNRESOLVED_SAMPLE)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        let extra = unresolved.len().saturating_sub(UNRESOLVED_SAMPLE);
        let suffix = if extra > 0 {
            format!(" (and {extra} more)")
        } else {
            String::new()
        };
        return Err(AppError::Validation(format!(
            "these cards weren't found in the catalog: {shown}{suffix}"
        )));
    }

    let cards = materialise(&counted)?;

    Ok(ResolvedDeck {
        source: "text",
        deck_ref: None,
        name: parsed.name,
        cards,
    })
}

// ---------- CardDef ----------

/// Where a loaded card starts at the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    /// Shuffled into the library.
    Main,
    /// The command zone, as a commander (Commander tables only).
    Commander,
    /// The command zone, as a companion — every format; public, not a commander.
    Companion,
    /// The hidden sideboard zone, outside the game.
    Sideboard,
}

/// A resolved line of a decklist, still counted rather than expanded.
struct CountedRow<'a> {
    card: &'a card::Model,
    slot: Slot,
    copies: usize,
}

/// A row's copy count as a non-negative `usize` (a negative quantity is nothing at all).
fn copies_of(quantity: i32) -> usize {
    usize::try_from(quantity).unwrap_or(0)
}

/// Where a (non-maybeboard) section's cards start, by its name — one rule for a stored deck
/// and a pasted list. The text grammar normalises its headers (`known_section_header`), so
/// `Companion(s)` and `Sideboard` arrive as the spellings these seams already know: the
/// companion first ([`is_companion_section_name`] — [`deck_zone`] files it beside the
/// sideboard, which is right for the deck analysis and wrong for a table), then
/// [`deck_zone`]'s sideboard and command zone. The maybeboard is decided *before* this, by
/// the caller (a stored deck's column, a pasted list's header).
fn slot_of_section(section: &str, uses_command_zone: bool) -> Slot {
    if is_companion_section_name(section) {
        return Slot::Companion;
    }
    match deck_zone(section) {
        DeckZone::Sideboard => Slot::Sideboard,
        DeckZone::Command if uses_command_zone => Slot::Commander,
        _ => Slot::Main,
    }
}

/// Expand counted rows into the flat `Vec<CardDef>` a seat stores — **after** checking the
/// total (every slot: deck, command zone, companion and sideboard alike — everything the seat
/// brings to the table) against [`MAX_DECK_CARDS`].
///
/// The order matters: a pasted `9999x Island` is refused by summing the quantities, so the
/// vector that would have held them is never allocated. Each copy is its own card at the table
/// (they get distinct instance ids when the game starts), which is why the list is flat.
fn materialise(rows: &[CountedRow<'_>]) -> Result<Vec<CardDef>, AppError> {
    let total = rows
        .iter()
        .fold(0usize, |sum, row| sum.saturating_add(row.copies));
    if total > MAX_DECK_CARDS {
        return Err(AppError::Validation(format!(
            "a deck may bring at most {MAX_DECK_CARDS} cards to the table (sideboard and \
             companion included); this one has {total}"
        )));
    }
    let mut out = Vec::with_capacity(total);
    for row in rows {
        if row.copies == 0 {
            continue;
        }
        let def = card_def(row.card, row.slot);
        for _ in 0..row.copies {
            out.push(def.clone());
        }
    }
    Ok(out)
}

/// A catalog row as the table sees it. Lean on purpose — the image is fetched through the
/// catalog proxy by `card_id`, and the faces carry just enough text for the hover preview.
fn card_def(card: &card::Model, slot: Slot) -> CardDef {
    let stored = stored_faces(card);
    // A double-faced card only has its own back image when the stored face carries one; the
    // SPA uses that to decide whether `?face=1` is worth requesting.
    let back_image = stored
        .get(1)
        .is_some_and(|face| face.image_normal.is_some() || face.image_small.is_some());

    let has_image = card.image_normal.is_some()
        || card.image_small.is_some()
        || card.image_large.is_some()
        || stored
            .iter()
            .any(|face| face.image_normal.is_some() || face.image_small.is_some());

    let faces: Vec<CardFace> = if stored.is_empty() {
        vec![CardFace {
            name: card.name.clone(),
            mana_cost: card.mana_cost.clone(),
            type_line: card.type_line.clone(),
            oracle_text: card.oracle_text.clone(),
            power: card.power.clone(),
            toughness: card.toughness.clone(),
            loyalty: card.loyalty.clone(),
        }]
    } else {
        stored
            .into_iter()
            .map(|face| CardFace {
                name: face.name.unwrap_or_else(|| card.name.clone()),
                mana_cost: face.mana_cost,
                type_line: face.type_line,
                oracle_text: face.oracle_text,
                power: face.power,
                toughness: face.toughness,
                loyalty: face.loyalty,
            })
            .collect()
    };

    CardDef {
        card_id: Some(card.external_id.clone()),
        game: card.game.clone(),
        name: card.name.clone(),
        faces,
        back_image,
        has_image,
        colors: card
            .colors
            .as_deref()
            .map(|colors| {
                colors
                    .split(',')
                    .filter(|c| !c.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default(),
        cmc: card.cmc,
        is_commander: slot == Slot::Commander,
        // A token printing in a decklist is still a token at the table: it ceases to exist
        // when it leaves the battlefield rather than going to a graveyard.
        is_token: card
            .type_line
            .as_deref()
            .is_some_and(|line| line.contains("Token")),
        is_companion: slot == Slot::Companion,
        is_sideboard: slot == Slot::Sideboard,
    }
}
