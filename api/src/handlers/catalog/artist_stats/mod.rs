//! Catalog **artist & art-tag statistics**: `GET /api/games/{game}/stats/artists?sort=` — who
//! illustrated the game's cards and what the art depicts. Non-financial, catalog-wide, the same
//! for every visitor.
//!
//! Per artist: printings illustrated, distinct artworks (`illustration_id` — a reprint of the
//! same painting counts once), first and last year active, and the artwork printed most. Over
//! the art: the most common subjects and the broad categories (Tagger art tags, which are
//! stored hierarchy-expanded — see [`tags`]), and each leaderboard artist's **signature tags**
//! (what they paint more often than the catalog does, with support floors).
//!
//! **Off the grids' fold.** Every count is over the listed printings of
//! [`crate::handlers::catalog::catalog_cards`], so a folded foil-★ variant never counts as a
//! printing of its own. A co-credit (`"A & B"`) is split and each co-artist credited with the
//! whole printing, keyed by name — unless the printing records exactly one artist id, when the
//! ampersand is part of one artist's name ([`aggregate`]).
//!
//! **Computed once per catalog epoch, never per request** ([`cache`]): one keyset-paged fold of
//! the listed printings and one of the art-tag mapping ([`load`]), merged in Rust (pure,
//! unit-tested [`aggregate`] / [`tags`]), every `sort`'s body serialized from that one pass.
//! The parameter space is closed (two orderings, else `422`), because it is the memo key and
//! the CDN's.
//!
//! **Tags absent is not zero:** without the art-tag data (`art_tags` empty — the Tagger ingest
//! hasn't run) `art_tags` and every artist's tag fields are `null`.

mod aggregate;
mod cache;
mod dto;
mod load;
mod tags;

use std::collections::{HashMap, HashSet};

use axum::extract::State;
use serde::Deserialize;

use crate::analytics_cache::json_body_response;
use crate::error::AppError;
use crate::extract::{Path, Query};
use crate::handlers::shared::{CardResponse, require_game};
use crate::state::AppState;

pub use cache::ArtistStatsCache;
pub use dto::{
    ArtTagRow, ArtTagStats, ArtistArtwork, ArtistLeaderboard, ArtistRow, ArtistStats, SignatureTag,
};

pub(crate) use aggregate::printed_art_credit;
use aggregate::{ArtistSort, Catalog, year};
use cache::StatsBodies;
use tags::{TagCount, TagStats, tag_stats};

/// Rows on the leaderboard.
const LEADERBOARD_LIMIT: usize = 100;
/// The ordering answered when the caller names none.
const DEFAULT_SORT: ArtistSort = ArtistSort::Printings;

/// `?sort=`, optional. Parsed as a string so a bad value is our JSON `422`.
#[derive(Debug, Default, Deserialize)]
pub struct ArtistStatsParams {
    #[serde(default)]
    pub sort: Option<String>,
}

fn parse_sort(value: Option<&str>) -> Result<ArtistSort, AppError> {
    let Some(value) = value.map(str::trim).filter(|v| !v.is_empty()) else {
        return Ok(DEFAULT_SORT);
    };
    ArtistSort::ALL
        .into_iter()
        .find(|sort| sort.token() == value)
        .ok_or_else(|| {
            AppError::Validation(format!(
                "unknown sort {value:?}; expected printings or illustrations"
            ))
        })
}

/// Artist statistics
///
/// `GET /api/games/{game}/stats/artists` -> the game's artist leaderboard (the top 100 by
/// printings or by distinct artworks, each with their active years, most-printed artwork and —
/// when the art-tag data is loaded — signature art tags) and what the catalog's art depicts
/// (the most common art-tag subjects and broad categories). Counted over the listed printings
/// (a folded foil-★ variant is part of its base); a co-credit counts for each artist. The same
/// for every visitor and CDN-cacheable.
#[utoipa::path(
    get,
    path = "/api/games/{game}/stats/artists",
    tag = "Catalog",
    params(
        ("game" = String, Path, description = "Game id slug, e.g. `mtg`"),
        ("sort" = Option<String>, Query, description = "Leaderboard order: `printings` (default) or `illustrations` (distinct artworks)."),
    ),
    responses(
        (status = 200, description = "The game's artist and art-tag statistics.", body = ArtistStats),
        (status = 404, description = "Unknown game."),
        (status = 422, description = "Unknown `sort` value."),
    ),
)]
pub async fn artist_stats(
    State(state): State<AppState>,
    Path(game): Path<String>,
    Query(params): Query<ArtistStatsParams>,
) -> Result<axum::response::Response, AppError> {
    require_game(&game)?;
    let sort = parse_sort(params.sort.as_deref())?;
    let epoch = load::catalog_epoch(&state.db, &game).await?;
    let bodies = state
        .artist_stats
        .get_or_compute(&game, epoch, || compute_bodies(&state, &game))
        .await?;
    let body = bodies
        .body(sort)
        .ok_or_else(|| AppError::Internal(format!("artist stats body for {}", sort.token())))?;
    Ok(json_body_response(body.to_vec()))
}

/// One pass over the catalog and the tags, then a body per ordering.
async fn compute_bodies(state: &AppState, game: &str) -> Result<StatsBodies, AppError> {
    let catalog = load::load_catalog(&state.db, game).await?;
    let orders: Vec<(ArtistSort, Vec<u32>)> = ArtistSort::ALL
        .into_iter()
        .map(|sort| (sort, catalog.ranked(sort, LEADERBOARD_LIMIT)))
        .collect();
    let focus: Vec<u32> = orders
        .iter()
        .flat_map(|(_, order)| order.iter().copied())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let tag_stats = load::load_tags(&state.db, game, &catalog)
        .await?
        .map(|tags| tag_stats(&catalog, tags, &focus));

    // The shown artworks' representative printings, hydrated once for every ordering.
    let tops: HashMap<u32, (u32, u32)> = focus
        .iter()
        .filter_map(|&artist| {
            let top = catalog.artists[artist as usize].top_artwork(&catalog.artworks)?;
            Some((artist, top))
        })
        .collect();
    let cards = load::hydrate(
        &state.db,
        game,
        tops.values()
            .map(|&(artwork, _)| catalog.artworks[artwork as usize].representative.id)
            .collect::<HashSet<_>>()
            .into_iter()
            .collect(),
    )
    .await?;

    let art_tags = tag_stats.as_ref().map(art_tag_dto);
    let mut by_sort = Vec::with_capacity(orders.len());
    for (sort, order) in &orders {
        let response = ArtistStats {
            sort: sort.token().to_string(),
            artists: ArtistLeaderboard {
                total_artists: catalog.artists.len() as u32,
                printings: catalog.printings,
                credited_printings: catalog.credited_printings,
                multi_artist_printings: catalog.multi_artist_printings,
                illustrations: catalog.artworks.len() as u32,
                limit: LEADERBOARD_LIMIT as u32,
                rows: order
                    .iter()
                    .map(|&artist| artist_row(&catalog, artist, &tops, &cards, tag_stats.as_ref()))
                    .collect(),
            },
            art_tags: art_tags.clone(),
            signature_min_artworks: tags::MIN_ARTIST_ARTWORKS,
            signature_min_support: tags::MIN_SUPPORT,
            signature_min_lift: tags::MIN_LIFT,
        };
        let body = serde_json::to_vec(&response)
            .map_err(|err| AppError::Internal(format!("serialize artist stats: {err}")))?;
        by_sort.push((*sort, body));
    }
    Ok(StatsBodies { by_sort })
}

fn artist_row(
    catalog: &Catalog,
    index: u32,
    tops: &HashMap<u32, (u32, u32)>,
    cards: &HashMap<i32, CardResponse>,
    tag_stats: Option<&TagStats>,
) -> ArtistRow {
    let artist = &catalog.artists[index as usize];
    let top_artwork = tops.get(&index).and_then(|&(artwork, printings)| {
        let artwork = &catalog.artworks[artwork as usize];
        let card = cards.get(&artwork.representative.id)?;
        Some(ArtistArtwork {
            illustration_id: artwork.illustration_id.clone(),
            name: artwork.representative.name.clone(),
            printings,
            card_id: card.id.clone(),
            set_code: card.set_code.clone(),
            collector_number: card.collector_number.clone(),
            has_image: card.has_image,
        })
    });
    let profile = tag_stats.and_then(|stats| Some((stats, stats.by_artist.get(&index)?)));
    ArtistRow {
        name: artist.name.clone(),
        printings: artist.printings,
        illustrations: artist.illustrations(),
        first_year: year(artist.first),
        last_year: year(artist.last),
        top_artwork,
        tagged_artworks: profile.map(|(_, p)| p.tagged_artworks),
        signature_tags: profile.and_then(|(stats, p)| {
            p.signature.as_ref().map(|signature| {
                signature
                    .iter()
                    .map(|s| SignatureTag {
                        slug: stats.tags[s.tag].slug.clone(),
                        label: stats.tags[s.tag].label.clone(),
                        artworks: s.artworks,
                        share: s.share,
                        catalog_share: s.catalog_share,
                        lift: s.lift,
                    })
                    .collect()
            })
        }),
    }
}

fn art_tag_dto(stats: &TagStats) -> ArtTagStats {
    let rows = |counts: &[TagCount]| -> Vec<ArtTagRow> {
        counts
            .iter()
            .map(|row| ArtTagRow {
                slug: stats.tags[row.tag].slug.clone(),
                label: stats.tags[row.tag].label.clone(),
                artworks: row.artworks,
                share: row.share,
                nested: row.nested,
            })
            .collect()
    };
    ArtTagStats {
        artworks: stats.artworks,
        tagged_artworks: stats.tagged_artworks,
        tags: stats.used_tags,
        common: rows(&stats.common),
        broad: rows(&stats.broad),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sort_parses_to_a_closed_set() {
        assert_eq!(parse_sort(None).unwrap(), ArtistSort::Printings);
        assert_eq!(parse_sort(Some(" ")).unwrap(), ArtistSort::Printings);
        assert_eq!(
            parse_sort(Some("illustrations")).unwrap(),
            ArtistSort::Illustrations
        );
        for bad in ["name", "Printings", "1"] {
            assert!(
                matches!(parse_sort(Some(bad)), Err(AppError::Validation(_))),
                "{bad}"
            );
        }
    }
}
