//! The **commander landscape**: `GET /api/games/{game}/stats/commander` — catalog-wide
//! statistics about who can lead a Commander deck and the combo and power-level data around
//! them, in one public, memoised body:
//!
//! 1. **Commanders per colour identity**, and how each identity has grown by the year of its
//!    cards' first printing.
//! 2. **The combo database's shape** (Commander Spellbook): combos per identity, per bracket
//!    tag, and the cards that are pieces of the most combos.
//! 3. **The Game Changers list**, and each identity's **most popular commanders by EDHREC's
//!    global rank**.
//!
//! **"Can be a commander" is the deck rules' answer, never a second guess.** A card counts when
//! the predicate the deck legality check applies to a `commander`-format command zone accepts
//! it ([`crate::handlers::decks::can_lead_commander_deck`] → `rules::can_lead`) and its own
//! Commander legality is `legal` — a banned or format-illegal card that the rules would let
//! lead is counted apart (`banned` / `not_legal`), and a card with no legality datum is
//! `unknown_legality`, never folded into the total. Cards are counted **once per gameplay
//! identity** (`oracle_id`, else the name — the deck folds' `identity_key`; a reversible
//! printing shares its card's oracle id since ingest), over the listed printings
//! (`catalog_cards`: no folded foil-★ variant). A card's year is its earliest printing's (the
//! printing's own date, else its set's).
//!
//! **Unavailable is never zero.** EDHREC ranks, the Game Changers flag and the combo tables
//! are each provider data a deployment may not have loaded; each section carries its own
//! `available`/`ranked_available` flag (an `IS NOT NULL` probe, or the shared combo probe)
//! and the SPA says "not loaded" instead of drawing zeros.
//!
//! **Computed once per epoch, never per request** ([`cache`]): one body per game, memoised
//! under the price epoch (which the sync tick — card sync and combo import included — bumps)
//! with the `BODY_TTL` backstop. The reads ([`load`]) are a keyset-paged scan of the
//! prefiltered listed printings, two probes, the flagged Game Changers and a few `GROUP BY`s
//! over the combo tables; the folds ([`fold`], [`combos`]) are pure. **The same for every
//! visitor**: no parameters, no auth, public catalog cache group (CDN + `ETag`). Not an MCP
//! tool.

mod cache;
mod combos;
mod dto;
mod fold;
mod identity;
mod load;

use axum::extract::State;

use crate::analytics_cache::json_body_response;
use crate::error::AppError;
use crate::extract::Path;
use crate::handlers::shared::require_game;
use crate::spellbook;
use crate::state::AppState;

pub use cache::CommanderStatsCache;
pub use dto::{
    ComboBracketCount, ComboCardCount, ComboIdentityCount, CommanderComboStats, CommanderCounts,
    CommanderIdentity, CommanderLandscape, GameChangerCard, GameChangerList, RankedCommander,
};

/// Commander landscape
///
/// `GET /api/games/{game}/stats/commander` -> how many cards can lead a Commander deck in
/// each of the 32 colour identities and how that grew by year of first printing, each
/// identity's most popular commanders by EDHREC's global rank, the Commander Spellbook combo
/// database by identity, bracket tag and most-combo'd card, and the Game Changers list.
/// Counted once per card (`oracle_id`). A dataset that isn't loaded answers `available:
/// false` (never zeros that read as "none"). The same for every visitor and CDN-cacheable.
#[utoipa::path(
    get,
    path = "/api/games/{game}/stats/commander",
    tag = "Catalog",
    params(("game" = String, Path, description = "Game id slug, e.g. `mtg`")),
    responses(
        (status = 200, description = "The game's commander landscape.", body = CommanderLandscape),
        (status = 404, description = "Unknown game."),
    ),
)]
pub async fn commander_stats(
    State(state): State<AppState>,
    Path(game): Path<String>,
) -> Result<axum::response::Response, AppError> {
    require_game(&game)?;
    let epoch = state.analytics_cache.price_epoch(&game).await;
    let body = state
        .commander_stats
        .get_or_compute(&game, epoch, || compute_body(&state, &game))
        .await?;
    Ok(json_body_response(body.to_vec()))
}

/// Read, fold and serialize the game's landscape.
async fn compute_body(state: &AppState, game: &str) -> Result<Vec<u8>, AppError> {
    let landscape = compute(state, game).await?;
    serde_json::to_vec(&landscape)
        .map_err(|err| AppError::Internal(format!("serialize commander landscape: {err}")))
}

async fn compute(state: &AppState, game: &str) -> Result<CommanderLandscape, AppError> {
    let db = &state.db;
    let commanders = fold::fold_commanders(load::scan_printings(db, game).await?);
    let landscape = fold::bucket(&commanders);
    let ranked_available = load::ranks_loaded(db, game).await?;
    let game_changers = load::game_changers(db, game).await?;
    let combo_groups = load::combo_groups(db, game).await?;

    let combos = match combo_groups {
        None => combo_stats(false, 0, 0, &[], &[], Vec::new(), &Default::default()),
        Some(groups) => {
            let top = combos::top_cards(groups.by_card);
            let oracle_ids: Vec<String> = top.iter().map(|(oracle, _, _)| oracle.clone()).collect();
            let links = load::link_printings(db, game, &oracle_ids).await?;
            combo_stats(
                true,
                groups.total,
                groups.commander_legal,
                &groups.by_identity,
                &groups.by_bracket,
                top,
                &links,
            )
        }
    };

    Ok(CommanderLandscape {
        commanders: commander_counts(landscape, ranked_available),
        combos,
        game_changers: match game_changers {
            None => GameChangerList {
                available: false,
                total: 0,
                cards: Vec::new(),
            },
            Some(printings) => {
                let (total, cards) = fold::fold_game_changers(printings);
                GameChangerList {
                    available: true,
                    total,
                    cards: cards
                        .into_iter()
                        .map(|card| GameChangerCard {
                            card_id: card.card_id,
                            name: card.name,
                            identity: identity::letters(card.identity),
                            can_lead: card.can_lead,
                        })
                        .collect(),
                }
            }
        },
    })
}

fn commander_counts(landscape: fold::Landscape, ranked_available: bool) -> CommanderCounts {
    CommanderCounts {
        total: landscape.total,
        banned: landscape.banned,
        not_legal: landscape.not_legal,
        unknown_legality: landscape.unknown_legality,
        years: landscape.years,
        undated: landscape.undated,
        ranked_available,
        popular_limit: fold::POPULAR_PER_IDENTITY as u32,
        identities: landscape
            .buckets
            .into_iter()
            .map(|(identity, bucket)| CommanderIdentity {
                identity: identity::letters(identity),
                count: bucket.count,
                banned: bucket.banned,
                by_year: bucket.by_year,
                undated: bucket.undated,
                popular: bucket
                    .popular
                    .into_iter()
                    .map(|p| RankedCommander {
                        card_id: p.card_id,
                        name: p.name,
                        edhrec_rank: p.edhrec_rank,
                    })
                    .collect(),
                unranked: bucket.unranked,
            })
            .collect(),
    }
}

fn combo_stats(
    available: bool,
    total: u64,
    commander_legal: u64,
    by_identity: &[(String, i64)],
    by_bracket: &[(String, i64)],
    top: Vec<combos::PieceGroup>,
    links: &std::collections::HashMap<String, String>,
) -> CommanderComboStats {
    let clamp = |n: u64| u32::try_from(n).unwrap_or(u32::MAX);
    CommanderComboStats {
        available,
        total: clamp(total),
        commander_legal: clamp(commander_legal),
        by_identity: combos::by_identity(by_identity)
            .into_iter()
            .map(|(identity, count)| ComboIdentityCount {
                identity: identity::letters(identity),
                count,
            })
            .collect(),
        by_bracket: combos::by_bracket(by_bracket)
            .into_iter()
            .map(|(tag, count)| ComboBracketCount { tag, count })
            .collect(),
        top_cards: top
            .into_iter()
            .map(|(oracle_id, name, count)| ComboCardCount {
                card_id: links.get(&oracle_id).cloned(),
                oracle_id,
                name,
                combos: u32::try_from(count.max(0)).unwrap_or(u32::MAX),
            })
            .collect(),
        top_cards_limit: combos::TOP_CARDS as u32,
        source: spellbook::ATTRIBUTION.to_string(),
        source_url: spellbook::SITE_URL.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unavailable_combo_section_is_flagged_and_still_lists_32_identities() {
        let stats = combo_stats(false, 0, 0, &[], &[], Vec::new(), &Default::default());
        assert!(!stats.available);
        assert_eq!(stats.by_identity.len(), 32);
        assert!(stats.by_bracket.is_empty() && stats.top_cards.is_empty());
        assert_eq!(stats.source, spellbook::ATTRIBUTION);
    }

    #[test]
    fn top_cards_link_to_a_printing_only_when_the_catalog_holds_one() {
        let links = [("o1".to_string(), "card-1".to_string())].into();
        let stats = combo_stats(
            true,
            2,
            1,
            &[("W".into(), 2)],
            &[("R".into(), 2)],
            vec![
                ("o1".into(), "One".into(), 2),
                ("o2".into(), "Two".into(), 1),
            ],
            &links,
        );
        assert_eq!(stats.top_cards[0].card_id.as_deref(), Some("card-1"));
        assert_eq!(stats.top_cards[1].card_id, None);
        assert_eq!(stats.by_identity[1].identity, ["W"]);
        assert_eq!(stats.by_identity[1].count, 2);
        assert_eq!(stats.by_bracket[0].tag.as_deref(), Some("R"));
        assert_eq!(stats.top_cards_limit, 25);
    }
}
