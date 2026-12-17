//! The artist & art-tag statistics' wire types. Counts are plain numbers, shares `f64` in
//! `0..=1`. `art_tags` and every artist's `tagged_artworks` / `signature_tags` are `null` when
//! the art-tag data isn't loaded (the Tagger ingest hasn't run) — never zeros or `[]`, which
//! would claim the art was looked at and nothing found.

use serde::Serialize;

/// The game's artist leaderboard and what its art depicts, for one leaderboard ordering.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ArtistStats {
    /// The leaderboard ordering answered: `printings` or `illustrations`.
    pub sort: String,
    pub artists: ArtistLeaderboard,
    /// What the catalog's art depicts, from Scryfall Tagger art tags. `null` when the art-tag
    /// data isn't loaded.
    pub art_tags: Option<ArtTagStats>,
    /// The signature-tag measure's floors: an artist needs at least `signature_min_artworks`
    /// tagged artworks to get signature tags at all, and a tag must sit on at least
    /// `signature_min_support` of them and on a share of them at least `signature_min_lift`×
    /// the catalog's share.
    pub signature_min_artworks: u32,
    pub signature_min_support: u32,
    pub signature_min_lift: f64,
}

/// The leaderboard and the exact catalog-wide totals it is cut from.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ArtistLeaderboard {
    /// Distinct credited artists (a co-credit counts each name).
    pub total_artists: u32,
    /// Listed printings counted (folded foil-★ variants are part of their base printing).
    pub printings: u32,
    /// How many of them credit at least one artist.
    pub credited_printings: u32,
    /// How many credit two or more artists (`"A & B"`) — each co-artist is credited with the
    /// printing, so the per-artist counts sum to more than `credited_printings` (its artwork
    /// too, except on a double-sided layout: there only the front-face artist's).
    pub multi_artist_printings: u32,
    /// Distinct artworks (`illustration_id`) among the listed printings.
    pub illustrations: u32,
    /// The most rows `rows` holds.
    pub limit: u32,
    /// The top artists by `sort` (ties: the other measure, then name).
    pub rows: Vec<ArtistRow>,
}

/// One artist's catalog record.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ArtistRow {
    /// The name as credited on the card (a co-credit split into its names).
    pub name: String,
    /// Listed printings crediting this artist.
    pub printings: u32,
    /// Distinct artworks credited to them — a reprint of the same painting counts once. On a
    /// double-sided layout the stored artwork is the front face's, credited to the front-face
    /// artist alone.
    pub illustrations: u32,
    /// The release year of the artist's first and latest printing (the printing's own date,
    /// else its set's); `null` when none is dated.
    pub first_year: Option<i32>,
    pub last_year: Option<i32>,
    /// The artwork of theirs printed the most times; `null` when no artwork is credited to
    /// them — e.g. a back-face artist whose double-sided printings carry only the front
    /// face's.
    pub top_artwork: Option<ArtistArtwork>,
    /// How many of the artist's artworks carry at least one art tag. `null` when the art-tag
    /// data isn't loaded.
    pub tagged_artworks: Option<u32>,
    /// The art tags over-represented in this artist's work, strongest first (at most 5).
    /// `null` when the art-tag data isn't loaded **or** the artist has fewer than
    /// `signature_min_artworks` tagged artworks; `[]` when none clears the floors.
    pub signature_tags: Option<Vec<SignatureTag>>,
}

/// One artwork, shown through one of its printings (the earliest).
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ArtistArtwork {
    pub illustration_id: String,
    /// The card name on that printing.
    pub name: String,
    /// How many of the artist's listed printings use this artwork.
    pub printings: u32,
    /// The printing's card id — `/api/games/{game}/cards/{id}` and its image route.
    pub card_id: String,
    pub set_code: String,
    pub collector_number: String,
    pub has_image: bool,
}

/// One art tag over-represented in an artist's work.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct SignatureTag {
    /// The tag slug — what the `art:` search filter matches.
    pub slug: String,
    pub label: String,
    /// How many of the artist's tagged artworks carry it.
    pub artworks: u32,
    /// `artworks` over the artist's tagged artworks.
    pub share: f64,
    /// The share of all tagged artworks in the catalog that carry it.
    pub catalog_share: f64,
    /// `share / catalog_share` — how many times more often the artist paints it.
    pub lift: f64,
}

/// What the catalog's art depicts.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ArtTagStats {
    /// Distinct artworks among the listed printings.
    pub artworks: u32,
    /// How many of them carry at least one art tag (Tagger coverage is incomplete) — the
    /// denominator of every share.
    pub tagged_artworks: u32,
    /// Distinct tags on at least one listed artwork.
    pub tags: u32,
    /// The most common **subjects**: the most-used tags with the broad categories set aside.
    /// Tags are stored hierarchy-expanded (an artwork tagged `squirrel` also carries `rodent`
    /// and `animal`), so the raw counts are topped by ancestors; a tag is set aside as broad
    /// when another of the most-used tags nests wholly inside it.
    pub common: Vec<ArtTagRow>,
    /// The broad categories set aside from `common`, by count.
    pub broad: Vec<ArtTagRow>,
}

/// One art tag's catalog count.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ArtTagRow {
    pub slug: String,
    pub label: String,
    /// Distinct listed artworks carrying it (its descendants' included).
    pub artworks: u32,
    /// `artworks` over `tagged_artworks`.
    pub share: f64,
    /// How many of the most-used tags nest wholly inside this one (0 in `common`).
    pub nested: u32,
}
