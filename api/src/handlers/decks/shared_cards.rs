//! Cards shared across decks (issue #762, part 1): the cards the caller **holds at least once**
//! that two or more of the chosen decks run, in more copies between them than the collection
//! holds — "I own one Mana Crypt and it's in four decks", or "can I bring these three decks
//! to game night without proxies?".
//!
//! It is the shopping list's other half. `GET …/needed` (and its `demand=max` mode) answers
//! "what must I buy"; this answers "which of what I already own must move between decks".
//! A card no copy of which is held is never listed here (that is a purchase, the needed
//! list's question), nor is a card only one chosen deck runs (a deck that wants more copies
//! than are held is short, not contended — again the needed list's answer).
//!
//! **Scope** is all of the caller's decks of the game (the default), a list of deck ids, or a
//! folder — never both of the last two (`422`). Unlike the needed list's `deck_id`, the scope
//! *is* the demand here: the question is whether these decks can be sleeved at once. A deck id
//! that isn't the caller's (or is another game's) is the deck routes' one **404 "deck not
//! found"**, and a folder that isn't is the folder routes' **404 "folder not found"**.
//!
//! **The fold is the needed list's own pieces** ([`super::needed`]'s `scan`): the caller's
//! decks first (a `deck_card` has no `user_id`), their deck-proper rows — **maybeboards
//! skipped, sideboards counted** — and the collection's supply, folded by gameplay identity
//! ([`identity_key`]: oracle id, else name) over **any printing, finishes combined**. A deck's
//! demand for a card is the sum of its own rows; `required` sums those over the chosen decks.
//!
//! Every entry names each contending deck with its copies and the **external card ids** it
//! runs for the card, so a deck page that fetched the all-decks read once can mark a row of
//! deck X as contended by matching `(deck id, card id)` — no guessing at identities the wire
//! does not carry.
//!
//! A read (`AuthUser`), no-store, in the per-user **Analytics** rate class (a whole-account
//! demand scan against the whole collection, the needed buy list's shape); the MCP
//! `get_shared_cards` tool is the same core, charging that class in-tool.

use std::collections::{BTreeMap, HashMap, HashSet};

use axum::{Json, extract::State};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QuerySelect};
use serde::{Deserialize, Serialize};

use crate::auth::extractor::AuthUser;
use crate::entities::prelude::Deck;
use crate::entities::{card, deck};
use crate::error::AppError;
use crate::extract::{Path, Query};
use crate::handlers::shared::{CardResponse, require_game};
use crate::state::AppState;

use super::folders::load_folder;
use super::needed::{
    collection_supply, deck_proper_rows, identity_key, owned_decks, representative,
};

/// The most deck ids one `deck_ids` filter may name — far above "three decks for game
/// night", and it bounds the query string and the `IN` list.
pub(crate) const MAX_SHARED_DECK_IDS: usize = 200;

/// Query for `GET /api/decks/{game}/shared-cards`: at most one of a comma-separated
/// `deck_ids` list (the repo's list-param convention, like the stats read's `sections=`)
/// or a `folder_id`; neither means every deck of the game.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct SharedCardsParams {
    #[serde(default)]
    pub deck_ids: Option<String>,
    #[serde(default)]
    pub folder_id: Option<i32>,
}

/// Which of the caller's decks the contention read compares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SharedScope {
    /// Every deck of the game.
    All,
    /// These deck ids — distinct, non-empty, at most [`MAX_SHARED_DECK_IDS`].
    Decks(Vec<i32>),
    /// The decks filed in this folder.
    Folder(i32),
}

impl SharedScope {
    /// A scope over `ids`: duplicates dropped (in first-named order), an empty list or one
    /// over [`MAX_SHARED_DECK_IDS`] refused with a `422` — an empty list silently reading as
    /// "every deck" would answer a different question than the one asked.
    pub(crate) fn decks(ids: impl IntoIterator<Item = i32>) -> Result<Self, AppError> {
        let mut seen = HashSet::new();
        let ids: Vec<i32> = ids.into_iter().filter(|id| seen.insert(*id)).collect();
        if ids.is_empty() {
            return Err(AppError::Validation(
                "deck_ids must name at least one deck".to_string(),
            ));
        }
        if ids.len() > MAX_SHARED_DECK_IDS {
            return Err(AppError::Validation(format!(
                "deck_ids may name at most {MAX_SHARED_DECK_IDS} decks"
            )));
        }
        Ok(Self::Decks(ids))
    }

    /// The scope from both optional filters: neither is every deck, one is that filter, both
    /// is a `422` (a deck list and a folder are two different questions).
    pub(crate) fn from_parts(
        deck_ids: Option<Vec<i32>>,
        folder_id: Option<i32>,
    ) -> Result<Self, AppError> {
        match (deck_ids, folder_id) {
            (Some(_), Some(_)) => Err(AppError::Validation(
                "give deck_ids or folder_id, not both".to_string(),
            )),
            (Some(ids), None) => Self::decks(ids),
            (None, Some(folder_id)) => Ok(Self::Folder(folder_id)),
            (None, None) => Ok(Self::All),
        }
    }
}

impl SharedCardsParams {
    /// The scope these query params name. `deck_ids` parses as comma-separated integers;
    /// a part that isn't one is a `422` naming it, never silently dropped.
    pub(crate) fn scope(&self) -> Result<SharedScope, AppError> {
        let deck_ids = self
            .deck_ids
            .as_deref()
            .map(|raw| {
                raw.split(',')
                    .map(str::trim)
                    .filter(|part| !part.is_empty())
                    .map(|part| {
                        part.parse::<i32>()
                            .map_err(|_| AppError::Validation(format!("invalid deck id: {part}")))
                    })
                    .collect::<Result<Vec<i32>, AppError>>()
            })
            .transpose()?;
        SharedScope::from_parts(deck_ids, self.folder_id)
    }
}

/// One chosen deck that runs a [`SharedCard`].
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SharedCardDeck {
    pub id: i32,
    pub name: String,
    /// Copies (regular + foil, any printing) this deck runs, outside its maybeboards.
    pub quantity: i64,
    /// The **external** ids of the printings this deck runs for the card (most copies first),
    /// so a deck page can match one of its rows — `(deck id, card id)` — to this entry.
    pub card_ids: Vec<String>,
}

/// A card held at least once that two or more chosen decks run in more copies between them
/// than the collection holds. Ownership is by gameplay identity — any printing, regular and
/// foil copies combined — never an exact printing or finish.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SharedCard {
    /// A representative printing: the one the chosen decks run in the most copies.
    pub card: CardResponse,
    /// Copies the collection holds — any printing, both finishes (always ≥ 1).
    pub owned: i64,
    /// Copies the chosen decks run between them (each deck's rows summed, maybeboards
    /// skipped, sideboards counted).
    pub required: i64,
    /// `required − owned`, always &gt; 0: the copies that can't be in every deck at once.
    pub short_by: i64,
    /// Every chosen deck running the card (two or more), by name.
    pub decks: Vec<SharedCardDeck>,
}

/// The contention list's size.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SharedCardsTotals {
    /// Entries in `data`.
    pub cards: i64,
    /// The sum of every entry's `short_by`.
    pub copies_short: i64,
}

/// The folder a `folder_id`-scoped read compared.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SharedCardsFolder {
    pub id: i32,
    pub name: String,
}

/// `GET /api/decks/{game}/shared-cards`: the contended cards by name, with totals and the
/// scope compared.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SharedCards {
    /// The contended cards, by name.
    pub data: Vec<SharedCard>,
    pub totals: SharedCardsTotals,
    /// How many of the caller's decks the read compared (the scope's size).
    pub deck_count: i64,
    /// The folder compared, under `folder_id`; `null` otherwise.
    pub folder: Option<SharedCardsFolder>,
}

/// List held cards shared across decks
///
/// `GET /api/decks/{game}/shared-cards` -> the cards the caller holds at least once that two
/// or more of the chosen decks run in more copies between them than the collection holds,
/// by name: each with `owned`, `required`, `short_by` and every contending deck's copies and
/// card ids. Scope: every deck of the game (default), `deck_ids=1,2,3`, or `folder_id=` —
/// not both. Ownership folds by gameplay identity (oracle id, else name): any printing,
/// finishes combined. Maybeboards are skipped; sideboards count.
#[utoipa::path(
    get,
    path = "/api/decks/{game}/shared-cards",
    tag = "Decks",
    security(("api_key" = [])),
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("deck_ids" = Option<String>, Query, description = "Compare only these of the caller's decks: comma-separated deck ids (at most 200, duplicates ignored). Any id that isn't one of the caller's decks of this game is a 404 \"deck not found\". Not with `folder_id`."),
        ("folder_id" = Option<i32>, Query, description = "Compare only the decks filed in this folder of the caller's. A folder that isn't the caller's is a 404 \"folder not found\". Not with `deck_ids`."),
    ),
    responses(
        (status = 200, description = "Held cards the chosen decks contend for, by name: ownership by gameplay identity (any printing, finishes combined), maybeboards skipped, sideboards counted.", body = SharedCards),
        (status = 401, description = "Missing or invalid API key."),
        (status = 404, description = "Unknown game, a `deck_ids` entry that isn't one of the caller's decks, or a `folder_id` that isn't one of the caller's folders."),
        (status = 422, description = "Both `deck_ids` and `folder_id`, or a `deck_ids` list that is empty, malformed or over 200 ids."),
        (status = 429, description = "Over the per-user Analytics rate limit."),
    ),
)]
pub async fn shared_cards(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(game): Path<String>,
    Query(params): Query<SharedCardsParams>,
) -> Result<Json<SharedCards>, AppError> {
    require_game(&game)?;
    let scope = params.scope()?;
    Ok(Json(
        shared_cards_for(&state, user.id, &game, &scope).await?,
    ))
}

/// The decks a scope names, `(id, name)`, plus the folder for a folder scope — ownership
/// proved here, before any card is read.
async fn scoped_decks(
    state: &AppState,
    user_id: i32,
    game: &str,
    scope: &SharedScope,
) -> Result<(Vec<(i32, String)>, Option<SharedCardsFolder>), AppError> {
    let owned = || {
        Deck::find()
            .select_only()
            .column(deck::Column::Id)
            .column(deck::Column::Name)
            .filter(deck::Column::UserId.eq(user_id))
            .filter(deck::Column::Game.eq(game))
    };
    match scope {
        SharedScope::All => Ok((owned_decks(state, user_id, game).await?, None)),
        SharedScope::Decks(ids) => {
            let decks: Vec<(i32, String)> = owned()
                .filter(deck::Column::Id.is_in(ids.iter().copied()))
                .into_tuple()
                .all(&state.db)
                .await?;
            // `ids` is distinct, so a short answer means one of them isn't the caller's deck
            // of this game — the one "deck not found" every deck route gives.
            if decks.len() != ids.len() {
                return Err(AppError::NotFound("deck not found".to_string()));
            }
            Ok((decks, None))
        }
        SharedScope::Folder(folder_id) => {
            let folder = load_folder(state, user_id, game, *folder_id).await?;
            let decks: Vec<(i32, String)> = owned()
                .filter(deck::Column::FolderId.eq(folder.id))
                .into_tuple()
                .all(&state.db)
                .await?;
            Ok((
                decks,
                Some(SharedCardsFolder {
                    id: folder.id,
                    name: folder.name,
                }),
            ))
        }
    }
}

/// One identity's demand across the chosen decks.
#[derive(Default)]
struct Contention {
    /// Deck id -> card id -> copies that deck runs of that printing.
    per_deck: BTreeMap<i32, HashMap<i32, i64>>,
    /// card id -> (catalog row, copies across the chosen decks).
    printings: HashMap<i32, (card::Model, i64)>,
}

/// The contention list for `user_id`'s decks of `game` (already validated) in `scope`: the
/// core behind [`shared_cards`], shared with the MCP `get_shared_cards` tool.
pub(crate) async fn shared_cards_for(
    state: &AppState,
    user_id: i32,
    game: &str,
    scope: &SharedScope,
) -> Result<SharedCards, AppError> {
    let (decks, folder) = scoped_decks(state, user_id, game, scope).await?;
    let deck_count = decks.len() as i64;
    if decks.len() < 2 {
        // Contention needs two decks; one or none can't compete for a copy.
        return Ok(SharedCards {
            data: Vec::new(),
            totals: SharedCardsTotals {
                cards: 0,
                copies_short: 0,
            },
            deck_count,
            folder,
        });
    }
    let deck_names: HashMap<i32, String> = decks.iter().cloned().collect();
    let deck_ids: Vec<i32> = decks.iter().map(|(id, _)| *id).collect();

    let rows = deck_proper_rows(state, &deck_ids).await?;
    let supply = collection_supply(state, user_id, game).await?;

    let mut groups: HashMap<String, Contention> = HashMap::new();
    for (entry, card) in rows {
        let Some(card) = card else { continue };
        let copies = i64::from(entry.quantity) + i64::from(entry.foil_quantity);
        if copies <= 0 {
            continue;
        }
        let key = identity_key(card.oracle_id.as_deref(), &card.name);
        // Not held at all: a purchase, not a contention — skip before folding.
        if supply.by_identity.get(&key).copied().unwrap_or(0) <= 0 {
            continue;
        }
        let group = groups.entry(key).or_default();
        *group
            .per_deck
            .entry(entry.deck_id)
            .or_default()
            .entry(card.id)
            .or_default() += copies;
        group.printings.entry(card.id).or_insert((card, 0)).1 += copies;
    }

    let mut data: Vec<SharedCard> = Vec::new();
    for (key, group) in groups {
        if group.per_deck.len() < 2 {
            continue; // one deck wanting more than is held is short, not contended
        }
        let owned = supply.by_identity.get(&key).copied().unwrap_or(0);
        let required: i64 = group.per_deck.values().flat_map(|p| p.values()).sum();
        let short_by = required - owned;
        if owned <= 0 || short_by <= 0 {
            continue;
        }
        let Some(rep_id) = representative(
            group
                .printings
                .iter()
                .map(|(id, (_, copies))| (id, *copies)),
        ) else {
            continue; // unreachable: a group always has a printing
        };
        let external_ids: HashMap<i32, &str> = group
            .printings
            .iter()
            .map(|(id, (card, _))| (*id, card.external_id.as_str()))
            .collect();
        let mut contenders: Vec<SharedCardDeck> = group
            .per_deck
            .iter()
            .map(|(deck_id, printings)| {
                let mut held: Vec<(&str, i64)> = printings
                    .iter()
                    .filter_map(|(card_id, copies)| {
                        external_ids.get(card_id).map(|id| (*id, *copies))
                    })
                    .collect();
                held.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
                SharedCardDeck {
                    id: *deck_id,
                    name: deck_names.get(deck_id).cloned().unwrap_or_default(),
                    quantity: printings.values().sum(),
                    card_ids: held.into_iter().map(|(id, _)| id.to_string()).collect(),
                }
            })
            .collect();
        contenders.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
        let mut printings = group.printings;
        let Some((rep, _)) = printings.remove(&rep_id) else {
            continue; // unreachable: `rep_id` came from this map
        };
        data.push(SharedCard {
            card: CardResponse::from(rep),
            owned,
            required,
            short_by,
            decks: contenders,
        });
    }
    // By name, then by the external id — the needed list's order.
    data.sort_by(|a, b| {
        a.card
            .name
            .cmp(&b.card.name)
            .then_with(|| a.card.id.cmp(&b.card.id))
    });

    let totals = SharedCardsTotals {
        cards: data.len() as i64,
        copies_short: data.iter().map(|card| card.short_by).sum(),
    };
    Ok(SharedCards {
        data,
        totals,
        deck_count,
        folder,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(deck_ids: Option<&str>, folder_id: Option<i32>) -> SharedCardsParams {
        SharedCardsParams {
            deck_ids: deck_ids.map(str::to_string),
            folder_id,
        }
    }

    #[test]
    fn the_scope_is_all_a_deck_list_or_a_folder_never_both() {
        assert_eq!(params(None, None).scope().ok(), Some(SharedScope::All));
        assert_eq!(
            params(Some(" 3, 1,3 ,2 "), None).scope().ok(),
            Some(SharedScope::Decks(vec![3, 1, 2])),
            "trimmed, duplicates dropped in first-named order"
        );
        assert_eq!(
            params(None, Some(7)).scope().ok(),
            Some(SharedScope::Folder(7))
        );
        for bad in [
            params(Some("1"), Some(7)),
            params(Some(""), None),
            params(Some(" , "), None),
            params(Some("1,x"), None),
            params(Some("99999999999"), None),
        ] {
            assert!(
                matches!(bad.scope(), Err(AppError::Validation(_))),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn a_deck_list_is_capped() {
        let at_cap = (1..=MAX_SHARED_DECK_IDS as i32).collect::<Vec<_>>();
        assert!(SharedScope::decks(at_cap.clone()).is_ok());
        // Duplicates don't count against the cap.
        assert!(SharedScope::decks(at_cap.iter().chain(&at_cap).copied()).is_ok());
        let over = (1..=MAX_SHARED_DECK_IDS as i32 + 1).collect::<Vec<_>>();
        assert!(matches!(
            SharedScope::decks(over),
            Err(AppError::Validation(_))
        ));
    }
}
