//! Reading a draft: decode the stored table, load the card facts the engine needs and the
//! catalog rows the wire needs, and build the owner's view — the one place that decides what
//! of the table a response may show (hidden information: no bot's picks, pack or deck
//! before the draft is complete).

use std::collections::{HashMap, HashSet};

use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QuerySelect};

use crate::draft::build::BASIC_NAMES;
use crate::draft::engine::passes_left;
use crate::draft::facts::COLORS;
use crate::draft::{
    AutoBuild, CardFacts, CardFactsRow, DraftCard, FactsMap, Table, TableState, color_letters,
};
use crate::entities::prelude::{Card, Deck};
use crate::entities::{card, deck, draft_session};
use crate::error::AppError;
use crate::handlers::shared::CardResponse;
use crate::state::AppState;

use super::{
    DraftBasicLands, DraftBotSeat, DraftCardView, DraftDeckSummary, DraftSessionSummary,
    DraftSessionView, STATUS_COMPLETE, bot_name, unsigned,
};

/// Card ids per `IN (…)` chunk, under both backends' bind limits.
const CARDS_IN_CHUNK: usize = 900;

/// The stored table of `session`, as the engine's [`Table`].
pub(crate) fn decode_table(session: &draft_session::Model) -> Result<Table, AppError> {
    let state: TableState = serde_json::from_str(&session.state)
        .map_err(|err| AppError::Internal(format!("a stored draft table is unreadable: {err}")))?;
    Ok(Table {
        seed: u32::try_from(session.seed).unwrap_or(0),
        rounds: unsigned(session.packs_per_player),
        round: unsigned(session.round),
        complete: session.status == STATUS_COMPLETE,
        state,
    })
}

/// The table's state column.
pub(crate) fn encode_table(table: &Table) -> Result<String, AppError> {
    serde_json::to_string(&table.state)
        .map_err(|err| AppError::Internal(format!("failed to encode a draft table: {err}")))
}

/// Every card id anywhere at the table.
pub(crate) fn table_card_ids(table: &Table) -> Vec<i32> {
    let mut seen = HashSet::new();
    table
        .state
        .seats
        .iter()
        .flat_map(|seat| {
            seat.pack
                .iter()
                .chain(seat.picks.iter())
                .chain(seat.unopened.iter().flatten())
        })
        .map(|card| card.id)
        .filter(|id| seen.insert(*id))
        .collect()
}

/// The facts of `ids` — a few columns per card, chunked. A card whose row is gone has no
/// entry (the engine scores it as a plain common).
pub(crate) async fn load_facts(
    state: &AppState,
    game: &str,
    ids: &[i32],
) -> Result<FactsMap, AppError> {
    let mut out = FactsMap::with_capacity(ids.len());
    for chunk in ids.chunks(CARDS_IN_CHUNK) {
        let rows: Vec<CardFactsRow> = Card::find()
            .select_only()
            .column(card::Column::Id)
            .column(card::Column::Rarity)
            .column(card::Column::Colors)
            .column(card::Column::ColorIdentity)
            .column(card::Column::ManaCost)
            .column(card::Column::Cmc)
            .column(card::Column::TypeLine)
            .column(card::Column::EdhrecRank)
            .column(card::Column::PriceUsd)
            .filter(card::Column::Game.eq(game))
            .filter(card::Column::Id.is_in(chunk.iter().copied()))
            .into_model::<CardFactsRow>()
            .all(&state.db)
            .await?;
        for row in rows {
            out.insert(row.id, CardFacts::from_row(&row));
        }
    }
    Ok(out)
}

/// Whole catalog rows for `ids`, dressed for the wire.
async fn load_responses(
    state: &AppState,
    game: &str,
    ids: &[i32],
) -> Result<HashMap<i32, CardResponse>, AppError> {
    let mut out = HashMap::with_capacity(ids.len());
    for chunk in ids.chunks(CARDS_IN_CHUNK) {
        let rows = Card::find()
            .filter(card::Column::Game.eq(game))
            .filter(card::Column::Id.is_in(chunk.iter().copied()))
            .all(&state.db)
            .await?;
        for row in rows {
            out.insert(row.id, CardResponse::from(row));
        }
    }
    Ok(out)
}

/// Cards as the wire shows them; a card whose row vanished drops out.
fn dress(cards: &[DraftCard], responses: &HashMap<i32, CardResponse>) -> Vec<DraftCardView> {
    cards
        .iter()
        .filter_map(|card| {
            Some(DraftCardView {
                card: responses.get(&card.id)?.clone(),
                foil: card.foil,
            })
        })
        .collect()
}

/// An auto-build in outline. `main` indexes the seat's `picks`.
pub(crate) fn summarize(picks: &[DraftCard], build: &AutoBuild) -> DraftDeckSummary {
    let mut main_left: HashMap<DraftCard, u32> = HashMap::new();
    for card in &build.main {
        *main_left.entry(*card).or_default() += 1;
    }
    let mut main = Vec::new();
    for (at, card) in picks.iter().enumerate() {
        if let Some(left) = main_left.get_mut(card).filter(|left| **left > 0) {
            *left -= 1;
            main.push(u32::try_from(at).unwrap_or(u32::MAX));
        }
    }
    DraftDeckSummary {
        colors: color_letters(build.colors),
        main,
        spells: u32::try_from(build.main.len()).unwrap_or(u32::MAX),
        lands: build.land_count(),
        basics: build
            .basics
            .iter()
            .enumerate()
            .filter(|(_, count)| **count > 0)
            .map(|(colour, count)| DraftBasicLands {
                color: COLORS[colour].to_string(),
                name: BASIC_NAMES[colour].to_string(),
                count: *count,
            })
            .collect(),
        sideboard: u32::try_from(build.sideboard.len()).unwrap_or(u32::MAX),
    }
}

/// Which of `deck_ids` still name one of `user_id`'s decks — one bounded query for a whole
/// list. A draft's `deck_id` is FK-less (deleting the deck leaves the draft), so this is how
/// a deleted deck reads as `null` on the wire rather than as a dangling id.
pub(crate) async fn live_deck_ids(
    state: &AppState,
    user_id: i32,
    deck_ids: &[i32],
) -> Result<HashSet<i32>, AppError> {
    if deck_ids.is_empty() {
        return Ok(HashSet::new());
    }
    let ids: Vec<i32> = Deck::find()
        .select_only()
        .column(deck::Column::Id)
        .filter(deck::Column::UserId.eq(user_id))
        .filter(deck::Column::Id.is_in(deck_ids.iter().copied()))
        .into_tuple()
        .all(&state.db)
        .await?;
    Ok(ids.into_iter().collect())
}

/// `session.deck_id` if it still names one of the owner's decks, else `None`.
pub(crate) async fn live_deck_id(
    state: &AppState,
    session: &draft_session::Model,
) -> Result<Option<i32>, AppError> {
    let Some(deck_id) = session.deck_id else {
        return Ok(None);
    };
    let live = live_deck_ids(state, session.user_id, &[deck_id]).await?;
    Ok(live.contains(&deck_id).then_some(deck_id))
}

/// The owner's view of `session` (whose stored table is `table`). The seats' decks are the
/// builds frozen at completion ([`Table::seat_build`]), so facts load only for a table
/// finished before builds were frozen; while drafting the view needs only the rows of the
/// user's own pack and picks.
pub(crate) async fn session_view(
    state: &AppState,
    session: &draft_session::Model,
    table: &Table,
) -> Result<DraftSessionView, AppError> {
    let game = session.game.as_str();
    let seats = &table.state.seats;
    let user = seats.first().cloned().unwrap_or_default();

    // What may be shown: the user's own pack and picks, and — only once complete — every
    // bot's picks.
    let mut shown: Vec<DraftCard> = user.pack.iter().chain(user.picks.iter()).copied().collect();
    if table.complete {
        shown.extend(
            seats
                .iter()
                .skip(1)
                .flat_map(|seat| seat.picks.iter().copied()),
        );
    }
    let mut seen = HashSet::new();
    let ids: Vec<i32> = shown
        .iter()
        .map(|c| c.id)
        .filter(|id| seen.insert(*id))
        .collect();
    let responses = load_responses(state, game, &ids).await?;
    let facts = if table.complete && !table.builds_frozen() {
        load_facts(state, game, &ids).await?
    } else {
        FactsMap::new()
    };
    let deck_of =
        |seat: usize, picks: &[DraftCard]| summarize(picks, &table.seat_build(seat, &facts));

    let bots = seats
        .iter()
        .enumerate()
        .skip(1)
        .map(|(seat, s)| DraftBotSeat {
            seat: u32::try_from(seat).unwrap_or(u32::MAX),
            name: bot_name(seat),
            pick_count: u32::try_from(s.picks.len()).unwrap_or(u32::MAX),
            picks: table.complete.then(|| dress(&s.picks, &responses)),
            deck: table.complete.then(|| deck_of(seat, &s.picks)),
        })
        .collect();

    Ok(DraftSessionView {
        id: session.id,
        game: session.game.clone(),
        product_id: session.product_id.clone(),
        product_name: session.product_name.clone(),
        seed: table.seed,
        players: unsigned(session.players),
        packs_per_player: unsigned(session.packs_per_player),
        status: session.status.clone(),
        round: table.round,
        pick_number: unsigned(session.pick_number),
        pick_in_round: table.pick_in_round(),
        passing: if passes_left(table.round) {
            "left"
        } else {
            "right"
        }
        .to_string(),
        pack: dress(&user.pack, &responses),
        picks: dress(&user.picks, &responses),
        deck: table.complete.then(|| deck_of(0, &user.picks)),
        bots,
        deck_id: live_deck_id(state, session).await?,
        created_at: session.created_at,
        updated_at: session.updated_at,
    })
}

/// The list row of `session`; `live_decks` is [`live_deck_ids`] over the list's deck ids.
pub(crate) fn summary(
    session: &draft_session::Model,
    live_decks: &HashSet<i32>,
) -> Result<DraftSessionSummary, AppError> {
    let table = decode_table(session)?;
    Ok(DraftSessionSummary {
        id: session.id,
        product_id: session.product_id.clone(),
        product_name: session.product_name.clone(),
        players: unsigned(session.players),
        packs_per_player: unsigned(session.packs_per_player),
        status: session.status.clone(),
        round: unsigned(session.round),
        pick_number: unsigned(session.pick_number),
        pick_in_round: table.pick_in_round(),
        deck_id: session.deck_id.filter(|id| live_decks.contains(id)),
        created_at: session.created_at,
        updated_at: session.updated_at,
    })
}
