//! Card image fingerprints for the visual scanner.
//!
//! Builds and queries a perceptual-hash index over card images so a photographed
//! card can be identified without OCR. The heavy lifting is split cleanly:
//!
//! * **Data ops** here — enumerate card faces still needing a hash ([`pending_batch`]),
//!   [`upsert`] a row, [`load_index`] the current hashes into memory, and
//!   [`hash_image_bytes`] (decode + pHash a fetched image).
//! * **Matching** here too — [`FingerprintIndex`] is a read-only in-memory structure
//!   held in [`crate::state::AppState`] and rebuilt after each build/sync;
//!   [`FingerprintIndex::nearest`] is a brute-force Hamming scan (tens of milliseconds
//!   at most over ~90k entries × 56 variants), so there is no vector extension, no ANN, and no
//!   dialect-specific SQL — the fingerprint column is an opaque BLOB on both backends.
//! * **Orchestration** (the polite, incremental build loop) lives in
//!   [`crate::tasks`], which drives these ops behind the opt-in build flag.
//!
//! A normal self-host never runs the build: it imports a prebuilt index (distributed
//! via the dataset mirror) and fetches zero images.

use std::collections::{HashMap, HashSet};

use chrono::Utc;
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, DatabaseConnection, DbErr, EntityTrait,
    QueryFilter, QueryOrder, QuerySelect, TransactionTrait,
};

use crate::entities::prelude::{Card, CardFingerprint};
use crate::entities::{card, card_fingerprint};
use crate::phash::{PHASH_BYTES, hamming, phash_from_rgba};
use crate::scryfall::model::StoredFace;

/// One entry in the in-memory match index: the hash plus the card it identifies.
struct IndexEntry {
    game: String,
    external_id: String,
    face_index: i32,
    hash: [u8; PHASH_BYTES],
}

/// How many of a scan's variant hashes a printing is judged on: its closest few, averaged.
/// The single closest of dozens is an extreme value — the more variants a scan carries, the
/// likelier one stranger gets one lucky variant — while the right card is close under several
/// neighbouring variants at once.
const POOLED_VARIANTS: usize = 4;

impl IndexEntry {
    /// The summed Hamming distance to the [`POOLED_VARIANTS`] closest of the query's variant
    /// hashes (all of them, when there are fewer). Comparable between entries for the same
    /// `queries`; [`pooled_distance`] turns it into a distance.
    fn score(&self, queries: &[[u8; PHASH_BYTES]]) -> u32 {
        closest_sum::<POOLED_VARIANTS>(&self.hash, queries)
    }
}

/// The summed Hamming distance from `hash` to its `N` closest of `queries` (all of them, when
/// there are fewer).
fn closest_sum<const N: usize>(hash: &[u8; PHASH_BYTES], queries: &[[u8; PHASH_BYTES]]) -> u32 {
    // Ascending; every slot a short query leaves unused stays at the sentinel.
    let mut closest = [u32::MAX; N];
    for query in queries {
        // Insert by swapping down the slots, without a branch to mispredict: this runs
        // for every variant of every printing, and costs barely more than a plain minimum.
        let mut distance = hamming(hash, query);
        for slot in &mut closest {
            (*slot, distance) = ((*slot).min(distance), (*slot).max(distance));
        }
    }
    closest.iter().take(queries.len()).sum()
}

/// The distance an [`IndexEntry::score`] over `query_count` variants stands for: their mean,
/// rounded half up. A lone fingerprint's is its plain Hamming distance.
fn pooled_distance(score: u32, query_count: usize) -> u32 {
    rounded_mean(score, query_count.clamp(1, POOLED_VARIANTS) as u32)
}

/// `sum / count`, rounded half up.
fn rounded_mean(sum: u32, count: u32) -> u32 {
    (sum + count / 2) / count
}

/// How many of a scan's printing hashes a match is judged on. Fewer than
/// [`POOLED_VARIANTS`]: a scan sends only a handful, and half are the card the wrong way up.
const POOLED_PRINTING_VARIANTS: usize = 2;

/// A ranked match returned by [`FingerprintIndex::nearest`].
pub struct ScanHit {
    /// External (Scryfall) id of the matched printing.
    pub external_id: String,
    /// Which face matched (`0` for single-faced / front).
    pub face_index: i32,
    /// Hamming distance to the query (0 = identical; smaller is closer): the mean over its
    /// closest few variant hashes, rounded.
    pub distance: u32,
    /// The matched face's reference hash.
    hash: [u8; PHASH_BYTES],
}

impl ScanHit {
    /// The distance between the matched face and a second set of hashes of the same scan: the
    /// mean over its closest two, rounded. `None` without any. Says how the *listed* printings
    /// compare; it takes no part in finding or ordering them.
    pub fn printing_distance(&self, queries: &[[u8; PHASH_BYTES]]) -> Option<u32> {
        let pooled = queries.len().min(POOLED_PRINTING_VARIANTS) as u32;
        (pooled > 0).then(|| {
            let sum = closest_sum::<POOLED_PRINTING_VARIANTS>(&self.hash, queries);
            rounded_mean(sum, pooled)
        })
    }
}

/// One fingerprint borrowed from the live index for the dataset-mirror **export**
/// (see [`crate::catalog::fingerprint_sync`]). Borrows the index's own storage so
/// serializing the whole catalogue copies no strings/hashes.
pub struct ExportEntry<'a> {
    pub external_id: &'a str,
    pub face_index: i32,
    pub hash: &'a [u8; PHASH_BYTES],
}

/// One fingerprint parsed from a mirror payload for **import** into the local table
/// (see [`crate::catalog::fingerprint_sync`] and [`replace_all`]).
pub struct ImportRow {
    pub external_id: String,
    pub face_index: i32,
    pub hash: [u8; PHASH_BYTES],
}

/// Read-only nearest-neighbour index over every current-version fingerprint.
///
/// Rebuilt from the table at startup and after each build/sync pass, then swapped
/// into `AppState` behind an `Arc` (see [`crate::state::AppState::set_fingerprint_index`]).
/// Matching is a linear Hamming scan — trivially fast at this scale and identical on
/// SQLite and Postgres because the DB only ever does insert / select-all.
#[derive(Default)]
pub struct FingerprintIndex {
    entries: Vec<IndexEntry>,
}

impl FingerprintIndex {
    /// Number of fingerprints in the index.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the index holds no fingerprints (nothing to match against).
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Borrow every entry for `game` in a stable `(external_id, face_index)` order, for
    /// the dataset-mirror export. Sorting makes the serialized payload — and thus the
    /// `ETag` derived from it — deterministic regardless of the order the index was
    /// built in, so an unchanged index always re-serializes to the same bytes and a
    /// consumer's conditional request short-circuits to a `304`.
    pub fn export_entries(&self, game: &str) -> Vec<ExportEntry<'_>> {
        let mut rows: Vec<ExportEntry<'_>> = self
            .entries
            .iter()
            .filter(|e| e.game == game)
            .map(|e| ExportEntry {
                external_id: &e.external_id,
                face_index: e.face_index,
                hash: &e.hash,
            })
            .collect();
        rows.sort_by(|a, b| {
            a.external_id
                .cmp(b.external_id)
                .then_with(|| a.face_index.cmp(&b.face_index))
        });
        rows
    }

    /// The `top_k` printings nearest to the query for `game`, nearest first. `queries` is
    /// one or more variant hashes of the same scanned card (the crop plus small geometric
    /// corrections the client tries); each face is scored on the **mean of its four closest**
    /// variants, so a residually-rotated / loosely-cropped scan still matches its tight,
    /// upright reference while one lucky variant can't carry a stranger. At most one hit per
    /// printing (the best-matching face). Ranked on the exact mean, so hits reporting the same
    /// rounded distance are still nearest first; exact ties break by external id. Returns
    /// empty for no queries, `top_k == 0`, or an empty index.
    pub fn nearest(&self, game: &str, queries: &[[u8; PHASH_BYTES]], top_k: usize) -> Vec<ScanHit> {
        if queries.is_empty() || top_k == 0 || self.entries.is_empty() {
            return Vec::new();
        }
        // Dedupe to the best face per printing. Equal faces keep the lower index, so the
        // reported face never depends on the order the rows were loaded in.
        let mut best: HashMap<&str, (u32, i32, &[u8; PHASH_BYTES])> = HashMap::new();
        for entry in self.entries.iter().filter(|e| e.game == game) {
            let candidate = (entry.score(queries), entry.face_index, &entry.hash);
            best.entry(entry.external_id.as_str())
                .and_modify(|slot| *slot = candidate.min(*slot))
                .or_insert(candidate);
        }
        let mut ranked: Vec<_> = best.into_iter().collect();
        ranked.sort_unstable_by(|(a_id, (a_score, ..)), (b_id, (b_score, ..))| {
            a_score.cmp(b_score).then_with(|| a_id.cmp(b_id))
        });
        ranked.truncate(top_k);
        ranked
            .into_iter()
            .map(|(external_id, (score, face_index, hash))| ScanHit {
                external_id: external_id.to_string(),
                face_index,
                distance: pooled_distance(score, queries.len()),
                hash: *hash,
            })
            .collect()
    }

    /// The closest of the given printings to the query, whatever its global rank — ranked
    /// exactly as [`nearest`](Self::nearest) ranks (the same score, best face,
    /// ties by external id). `None` when none of them is in the index.
    pub fn nearest_among(
        &self,
        game: &str,
        queries: &[[u8; PHASH_BYTES]],
        external_ids: &HashSet<String>,
    ) -> Option<ScanHit> {
        if queries.is_empty() || external_ids.is_empty() {
            return None;
        }
        self.entries
            .iter()
            .filter(|e| e.game == game && external_ids.contains(&e.external_id))
            .map(|e| {
                (
                    e.score(queries),
                    e.external_id.as_str(),
                    e.face_index,
                    &e.hash,
                )
            })
            .min()
            .map(|(score, external_id, face_index, hash)| ScanHit {
                external_id: external_id.to_string(),
                face_index,
                distance: pooled_distance(score, queries.len()),
                hash: *hash,
            })
    }
}

/// Load every current-version fingerprint for all games into an in-memory index.
/// Selects only the columns the index needs (no timestamps / source hashes), so even
/// a full catalogue is a small, quick load at startup / after a build.
pub async fn load_index(
    db: &DatabaseConnection,
    algo_version: i32,
) -> Result<FingerprintIndex, DbErr> {
    let rows: Vec<(String, String, i32, Vec<u8>)> = CardFingerprint::find()
        .select_only()
        .column(card_fingerprint::Column::Game)
        .column(card_fingerprint::Column::ExternalId)
        .column(card_fingerprint::Column::FaceIndex)
        .column(card_fingerprint::Column::Fingerprint)
        .filter(card_fingerprint::Column::AlgoVersion.eq(algo_version))
        .into_tuple()
        .all(db)
        .await?;
    let entries = rows
        .into_iter()
        .filter_map(|(game, external_id, face_index, fp)| {
            // A row whose BLOB isn't exactly 32 bytes is corrupt (wrong algo width); skip
            // it rather than let a mis-sized hash produce a `u32::MAX` "never matches" row.
            let hash: [u8; PHASH_BYTES] = fp.as_slice().try_into().ok()?;
            Some(IndexEntry {
                game,
                external_id,
                face_index,
                hash,
            })
        })
        .collect();
    Ok(FingerprintIndex { entries })
}

/// One card face that still needs a fingerprint, with its `small` image URL.
#[derive(Debug, PartialEq, Eq)]
pub struct PendingFace {
    pub external_id: String,
    /// `0` for the front / a single-image card, then the face's position in `card_faces`.
    pub face_index: i32,
    pub image_url: String,
}

/// A window of the "faces needing a fingerprint" walk.
pub struct PendingBatch {
    /// Faces of this window's cards that lack a current fingerprint and have an image.
    pub faces: Vec<PendingFace>,
    /// The largest `cards.id` in the scanned window — advance the resume cursor to this
    /// even when every card was skipped. `None` when no candidate cards remained (done).
    pub last_id: Option<i32>,
}

/// The faces still lacking a current-version fingerprint among the next `batch_size`
/// **cards** after `after_id` (id-ordered, resumable). Decided per `(card, face)`, so an
/// index built before back faces were hashed backfills only those — a front already in the
/// table is never fetched again. Reads only the id / external id / layout / image columns —
/// never the wide card row — and checks existing fingerprints for just this window through
/// the unique index, so it stays off a full scan of the fingerprint table. Faces with no
/// usable `small` image are omitted from `faces` (nothing to hash) but their card still
/// advances `last_id`, so the walk always makes progress.
pub async fn pending_batch(
    db: &DatabaseConnection,
    game: &str,
    algo_version: i32,
    after_id: i32,
    batch_size: u64,
) -> Result<PendingBatch, DbErr> {
    type Row = (i32, String, Option<String>, Option<String>, Option<String>);
    let rows: Vec<Row> = Card::find()
        .select_only()
        .column(card::Column::Id)
        .column(card::Column::ExternalId)
        .column(card::Column::Layout)
        .column(card::Column::ImageSmall)
        .column(card::Column::CardFaces)
        .filter(card::Column::Game.eq(game))
        .filter(card::Column::Id.gt(after_id))
        .order_by_asc(card::Column::Id)
        .limit(batch_size)
        .into_tuple()
        .all(db)
        .await?;

    let last_id = rows.iter().map(|row| row.0).max();
    if last_id.is_none() {
        return Ok(PendingBatch {
            faces: Vec::new(),
            last_id: None,
        });
    }

    let external_ids: Vec<String> = rows.iter().map(|row| row.1.clone()).collect();
    let existing: HashSet<(String, i32)> = CardFingerprint::find()
        .select_only()
        .column(card_fingerprint::Column::ExternalId)
        .column(card_fingerprint::Column::FaceIndex)
        .filter(card_fingerprint::Column::Game.eq(game))
        .filter(card_fingerprint::Column::AlgoVersion.eq(algo_version))
        .filter(card_fingerprint::Column::ExternalId.is_in(external_ids))
        .into_tuple::<(String, i32)>()
        .all(db)
        .await?
        .into_iter()
        .collect();

    let faces = rows
        .into_iter()
        .flat_map(|(_, external_id, layout, image_small, card_faces)| {
            face_small_urls(layout.as_deref(), image_small, card_faces)
                .into_iter()
                .map(move |(face_index, image_url)| PendingFace {
                    external_id: external_id.clone(),
                    face_index,
                    image_url,
                })
        })
        .filter(|face| !existing.contains(&(face.external_id.clone(), face.face_index)))
        .collect();

    Ok(PendingBatch { faces, last_id })
}

/// Layouts whose back is not a card face worth recognising. An art-series back is a near
/// blank white panel with a line of artist credit, or the provider's "reverse face not yet
/// available" placeholder, so all ~2,800 of them hash alike: indexed, they would crowd each
/// other (and real candidates) out of the ranked list on any pale crop.
const GENERIC_BACK_LAYOUTS: &[&str] = &["art_series"];

/// Every distinct `small` image of a card as `(face_index, url)`, front first.
///
/// Index 0 is the top-level image if present, else the first stored face's (a card whose
/// faces are printed on separate sides carries no top-level image). A later face is listed
/// only when it has an image **of its own**: a split / adventure / flip card is one image
/// whose faces store none, and a URL already listed is dropped, so one image is never
/// hashed twice. Empty when nothing is usable — that card simply isn't fingerprinted.
fn face_small_urls(
    layout: Option<&str>,
    image_small: Option<String>,
    card_faces: Option<String>,
) -> Vec<(i32, String)> {
    let usable = |url: Option<String>| url.filter(|s| !s.trim().is_empty());
    let faces: Vec<StoredFace> = card_faces
        .as_deref()
        .and_then(|json| serde_json::from_str(json).ok())
        .unwrap_or_default();
    let mut faces = faces.into_iter().map(|face| usable(face.image_small));

    let first_face = faces.next().flatten();
    let mut urls: Vec<(i32, String)> = Vec::new();
    if let Some(front) = usable(image_small).or(first_face) {
        urls.push((0, front));
    }
    if layout.is_some_and(|layout| GENERIC_BACK_LAYOUTS.contains(&layout)) {
        return urls;
    }
    for (face_index, url) in (1..).zip(faces) {
        if let Some(url) = url
            && urls.iter().all(|(_, seen)| *seen != url)
        {
            urls.push((face_index, url));
        }
    }
    urls
}

/// Insert or update the fingerprint row for `(game, external_id, face_index)`, keyed by
/// the table's unique index so a rebuild replaces rather than duplicates.
#[allow(clippy::too_many_arguments)]
pub async fn upsert(
    db: &DatabaseConnection,
    game: &str,
    external_id: &str,
    face_index: i32,
    algo_version: i32,
    fingerprint: &[u8],
    source_size: &str,
    source_image_hash: &str,
) -> Result<(), DbErr> {
    let existing = CardFingerprint::find()
        .filter(card_fingerprint::Column::Game.eq(game))
        .filter(card_fingerprint::Column::ExternalId.eq(external_id))
        .filter(card_fingerprint::Column::FaceIndex.eq(face_index))
        .one(db)
        .await?;
    let now = Utc::now();
    match existing {
        Some(model) => {
            let mut active: card_fingerprint::ActiveModel = model.into();
            active.algo_version = Set(algo_version);
            active.fingerprint = Set(fingerprint.to_vec());
            active.source_size = Set(source_size.to_string());
            active.source_image_hash = Set(source_image_hash.to_string());
            active.updated_at = Set(now);
            active.update(db).await?;
        }
        None => {
            card_fingerprint::ActiveModel {
                game: Set(game.to_string()),
                external_id: Set(external_id.to_string()),
                face_index: Set(face_index),
                algo_version: Set(algo_version),
                fingerprint: Set(fingerprint.to_vec()),
                source_size: Set(source_size.to_string()),
                source_image_hash: Set(source_image_hash.to_string()),
                created_at: Set(now),
                updated_at: Set(now),
                ..Default::default()
            }
            .insert(db)
            .await?;
        }
    }
    Ok(())
}

/// Rows per `INSERT` when bulk-importing a mirror payload. Matches the sealed-product
/// import's batch size; well under both backends' bound-parameter limits (9 columns ×
/// 1000 = 9k params, vs SQLite's 32_766 and Postgres's 65_535).
const IMPORT_BATCH: usize = 1000;

/// Replace **all** current-version fingerprints for `game` with an imported set, in one
/// transaction (delete-then-bulk-insert). Used by the dataset-mirror import path (see
/// [`crate::catalog::fingerprint_sync`]): the mirror payload is the origin's complete,
/// authoritative index, so a full replace is correct — it also drops rows for printings
/// the origin has since removed, which an upsert-only merge never would. The imported
/// rows carry no `source_image_hash` (only the origin that fetched the image has it);
/// that field only gates an incremental *build*, which an importing self-host never runs.
/// Returns how many rows were written.
pub async fn replace_all(
    db: &DatabaseConnection,
    game: &str,
    algo_version: i32,
    source_size: &str,
    rows: Vec<ImportRow>,
) -> Result<usize, DbErr> {
    let now = Utc::now();
    let txn = db.begin().await?;
    CardFingerprint::delete_many()
        .filter(card_fingerprint::Column::Game.eq(game))
        .filter(card_fingerprint::Column::AlgoVersion.eq(algo_version))
        .exec(&txn)
        .await?;
    let count = rows.len();
    let mut iter = rows.into_iter();
    loop {
        let chunk: Vec<card_fingerprint::ActiveModel> = iter
            .by_ref()
            .take(IMPORT_BATCH)
            .map(|row| card_fingerprint::ActiveModel {
                game: Set(game.to_string()),
                external_id: Set(row.external_id),
                face_index: Set(row.face_index),
                algo_version: Set(algo_version),
                fingerprint: Set(row.hash.to_vec()),
                source_size: Set(source_size.to_string()),
                source_image_hash: Set(String::new()),
                created_at: Set(now),
                updated_at: Set(now),
                ..Default::default()
            })
            .collect();
        if chunk.is_empty() {
            break;
        }
        CardFingerprint::insert_many(chunk).exec(&txn).await?;
    }
    txn.commit().await?;
    Ok(count)
}

/// Load the full card rows for a set of external ids in one query, keyed by external id
/// — used by the scan endpoint to dress ranked hits with card detail.
pub async fn cards_by_external_id(
    db: &DatabaseConnection,
    game: &str,
    external_ids: Vec<String>,
) -> Result<HashMap<String, card::Model>, DbErr> {
    let rows = Card::find()
        .filter(card::Column::Game.eq(game))
        .filter(card::Column::ExternalId.is_in(external_ids))
        .all(db)
        .await?;
    Ok(rows
        .into_iter()
        .map(|card| (card.external_id.clone(), card))
        .collect())
}

/// The external ids of the printings numbered one of `numbers` in `set_code` — a seek on
/// `idx_cards_game_set_code_collector_number` (the raw column, so the caller supplies the
/// spellings). One row in practice; the pair isn't unique in the schema.
pub async fn printings_numbered(
    db: &DatabaseConnection,
    game: &str,
    set_code: &str,
    numbers: &[String],
) -> Result<HashSet<String>, DbErr> {
    Ok(Card::find()
        .select_only()
        .column(card::Column::ExternalId)
        .filter(card::Column::Game.eq(game))
        .filter(card::Column::SetCode.eq(set_code))
        .filter(card::Column::CollectorNumber.is_in(numbers.iter().cloned()))
        .into_tuple::<String>()
        .all(db)
        .await?
        .into_iter()
        .collect())
}

/// The external ids of every printing sharing an oracle id with one of `external_ids`
/// (those printings included). Empty for a printing with no oracle id.
pub async fn sibling_printings(
    db: &DatabaseConnection,
    game: &str,
    external_ids: &HashSet<String>,
) -> Result<HashSet<String>, DbErr> {
    let oracle_ids: Vec<String> = Card::find()
        .select_only()
        .column(card::Column::OracleId)
        .filter(card::Column::Game.eq(game))
        .filter(card::Column::ExternalId.is_in(external_ids.iter().cloned()))
        .filter(card::Column::OracleId.is_not_null())
        .into_tuple()
        .all(db)
        .await?;
    if oracle_ids.is_empty() {
        return Ok(HashSet::new());
    }
    Ok(Card::find()
        .select_only()
        .column(card::Column::ExternalId)
        .filter(card::Column::Game.eq(game))
        .filter(card::Column::OracleId.is_in(oracle_ids))
        .into_tuple::<String>()
        .all(db)
        .await?
        .into_iter()
        .collect())
}

/// Decode an image (JPEG/PNG) and compute its 256-bit pHash. `None` if the bytes don't
/// decode. Uses the same [`phash_from_rgba`] pipeline the browser runs on the camera
/// crop, so the reference hash and the query hash are directly comparable. The decoded
/// RGBA buffer is dropped as soon as the hash is computed — nothing is persisted.
pub fn hash_image_bytes(bytes: &[u8]) -> Option<[u8; PHASH_BYTES]> {
    let image = image::load_from_memory(bytes).ok()?;
    let rgba = image.to_rgba8();
    let (width, height) = (rgba.width() as usize, rgba.height() as usize);
    Some(phash_from_rgba(rgba.as_raw(), width, height))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ExtendedColorType, ImageEncoder};

    fn entry(game: &str, external_id: &str, hash: [u8; PHASH_BYTES]) -> IndexEntry {
        IndexEntry {
            game: game.to_string(),
            external_id: external_id.to_string(),
            face_index: 0,
            hash,
        }
    }

    #[test]
    fn nearest_ranks_by_hamming_and_filters_game() {
        let a = [0u8; PHASH_BYTES];
        let mut b = [0u8; PHASH_BYTES];
        let mut c = [0u8; PHASH_BYTES];
        b[0] = 0b0000_0001; // 1 bit from a
        c[0] = 0b0000_1111; // 4 bits from a
        let index = FingerprintIndex {
            entries: vec![
                entry("mtg", "a", a),
                entry("mtg", "b", b),
                entry("mtg", "c", c),
                entry("other", "z", a), // must be filtered out by game
            ],
        };

        let query = [0u8; PHASH_BYTES];
        let hits = index.nearest("mtg", &[query], 3);
        assert_eq!(hits.len(), 3);
        assert_eq!(hits[0].external_id, "a");
        assert_eq!(hits[0].distance, 0);
        assert_eq!(hits[1].external_id, "b");
        assert_eq!(hits[1].distance, 1);
        assert_eq!(hits[2].external_id, "c");
        assert_eq!(hits[2].distance, 4);
        // The other-game entry never appears.
        assert!(
            index
                .nearest("mtg", &[query], 10)
                .iter()
                .all(|h| h.external_id != "z")
        );
    }

    /// A hash with its first `bits` bits set, so distances between these are differences.
    fn bits(bits: usize) -> [u8; PHASH_BYTES] {
        std::array::from_fn(|i| {
            0xffu16.unbounded_shl(8 - bits.saturating_sub(i * 8).min(8) as u32) as u8
        })
    }

    #[test]
    fn a_score_is_the_mean_of_the_four_closest_variants() {
        let zero = entry("mtg", "a", bits(0));
        let distance = |variants: &[usize]| {
            let queries: Vec<_> = variants.iter().map(|&b| bits(b)).collect();
            pooled_distance(zero.score(&queries), queries.len())
        };
        assert_eq!(
            distance(&[37]),
            37,
            "a lone fingerprint is its plain distance"
        );
        assert_eq!(
            distance(&[10, 13]),
            12,
            "fewer than four: all of them, half up"
        );
        // The closest four wherever they sit, repeats counted; the far ones don't matter.
        assert_eq!(distance(&[200, 40, 10, 256, 20, 10, 41]), 20);
        assert_eq!(distance(&[20, 10, 10, 40, 41, 200]), 20);
    }

    #[test]
    fn a_printing_distance_judges_the_matched_face_on_its_two_closest() {
        let mut back = entry("mtg", "dfc", bits(100));
        back.face_index = 1;
        let index = FingerprintIndex {
            entries: vec![entry("mtg", "dfc", bits(0)), back],
        };
        // The scan matched the back, so the printing hashes are held against the back too.
        let hits = index.nearest("mtg", &[bits(101)], 1);
        assert_eq!((hits[0].face_index, hits[0].distance), (1, 1));
        let against = |sent: &[usize]| {
            let queries: Vec<_> = sent.iter().map(|&b| bits(b)).collect();
            hits[0].printing_distance(&queries)
        };
        assert_eq!(against(&[]), None);
        assert_eq!(against(&[90]), Some(10));
        // 5 and 10 are the closest two, half up; the front's exact hash is nowhere near.
        assert_eq!(against(&[0, 90, 200, 105]), Some(8));
        // A hinted hit carries the same reference.
        let only = HashSet::from(["dfc".to_string()]);
        let hinted = index.nearest_among("mtg", &[bits(101)], &only).unwrap();
        assert_eq!(hinted.printing_distance(&[bits(90)]), Some(10));
    }

    #[test]
    fn nearest_prefers_several_close_variants_to_one_lucky_one() {
        let index = FingerprintIndex {
            entries: vec![
                entry("mtg", "right", bits(0)),
                entry("mtg", "lucky", bits(100)),
            ],
        };
        // "lucky" is hit exactly by one variant, "right" is near four of them.
        let queries = [bits(100), bits(20), bits(21), bits(22), bits(23)];
        let hits = index.nearest("mtg", &queries, 2);
        assert_eq!(
            (hits[0].external_id.as_str(), hits[0].distance),
            ("right", 22)
        );
        assert_eq!(
            (hits[1].external_id.as_str(), hits[1].distance),
            ("lucky", 59)
        );
        // The hint lookup scores the same way.
        let only = HashSet::from(["lucky".to_string()]);
        let hinted = index.nearest_among("mtg", &queries, &only).expect("a hit");
        assert_eq!(hinted.distance, hits[1].distance);
    }

    #[test]
    fn nearest_ranks_on_the_exact_mean_not_the_rounded_one() {
        let index = FingerprintIndex {
            entries: vec![entry("mtg", "a", bits(0)), entry("mtg", "z", bits(1))],
        };
        // Means 10.25 and 9.75: both report 10, but "z" is closer and "a" sorts first by id.
        let mut off_line = bits(10);
        off_line[31] = 1; // 11 from "a", 10 from "z"
        let mut other = bits(0);
        other[31] = 0xff;
        other[30] = 0b11; // 10 from "a", 11 from "z"
        let hits = index.nearest("mtg", &[off_line, bits(10), bits(10), other], 2);
        assert_eq!((hits[0].distance, hits[1].distance), (10, 10));
        assert_eq!(hits[0].external_id, "z");
    }

    #[test]
    fn nearest_dedupes_to_the_best_face_per_printing() {
        let mut near = [0u8; PHASH_BYTES];
        let mut far = [0u8; PHASH_BYTES];
        near[0] = 0b0000_0001;
        far[0] = 0b1111_1111;
        let index = FingerprintIndex {
            entries: vec![
                IndexEntry {
                    game: "mtg".into(),
                    external_id: "dfc".into(),
                    face_index: 0,
                    hash: far,
                },
                IndexEntry {
                    game: "mtg".into(),
                    external_id: "dfc".into(),
                    face_index: 1,
                    hash: near,
                },
            ],
        };
        let hits = index.nearest("mtg", &[[0u8; PHASH_BYTES]], 5);
        assert_eq!(hits.len(), 1, "one hit per printing");
        assert_eq!(hits[0].face_index, 1, "keeps the closer face");
        assert_eq!(hits[0].distance, 1);
    }

    #[test]
    fn nearest_handles_empty_queries_and_zero_k() {
        let index = FingerprintIndex {
            entries: vec![entry("mtg", "a", [0u8; PHASH_BYTES])],
        };
        assert!(index.nearest("mtg", &[], 3).is_empty());
        assert!(index.nearest("mtg", &[[0u8; PHASH_BYTES]], 0).is_empty());
    }

    #[test]
    fn nearest_reports_the_lower_face_on_a_tie_whatever_the_load_order() {
        let face = |face_index| IndexEntry {
            game: "mtg".into(),
            external_id: "reversible".into(),
            face_index,
            hash: [7u8; PHASH_BYTES],
        };
        for order in [[0, 1], [1, 0]] {
            let index = FingerprintIndex {
                entries: order.into_iter().map(face).collect(),
            };
            let hits = index.nearest("mtg", &[[0u8; PHASH_BYTES]], 5);
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].face_index, 0);
        }
    }

    #[test]
    fn nearest_among_ranks_only_the_named_printings() {
        let mut far = [0u8; PHASH_BYTES];
        far[0] = 0b0000_0111;
        let index = FingerprintIndex {
            entries: vec![
                entry("mtg", "best", [0u8; PHASH_BYTES]),
                entry("mtg", "far", far),
                entry("mtg", "farther", [0xff; PHASH_BYTES]),
                entry("other", "best", [0u8; PHASH_BYTES]),
            ],
        };
        let query = [[0u8; PHASH_BYTES]];
        let ids = |ids: &[&str]| ids.iter().map(|s| s.to_string()).collect::<HashSet<_>>();
        let hit = index
            .nearest_among("mtg", &query, &ids(&["far", "farther", "unindexed"]))
            .expect("a hit");
        assert_eq!((hit.external_id.as_str(), hit.distance), ("far", 3));
        assert!(
            index
                .nearest_among("mtg", &query, &ids(&["unindexed"]))
                .is_none()
        );
        assert!(index.nearest_among("mtg", &query, &ids(&[])).is_none());
        assert!(index.nearest_among("mtg", &[], &ids(&["best"])).is_none());
    }

    /// `face_small_urls` over an optional top-level URL and per-face URLs.
    fn urls(layout: &str, top: Option<&str>, faces: &[Option<&str>]) -> Vec<(i32, String)> {
        let faces: Vec<serde_json::Value> = faces
            .iter()
            .map(|url| serde_json::json!({ "name": "Face", "image_small": url }))
            .collect();
        face_small_urls(
            Some(layout),
            top.map(str::to_string),
            (!faces.is_empty()).then(|| serde_json::to_string(&faces).unwrap()),
        )
    }

    fn listed(expected: &[(i32, &str)]) -> Vec<(i32, String)> {
        expected.iter().map(|(i, u)| (*i, u.to_string())).collect()
    }

    #[test]
    fn face_urls_list_the_front_and_every_face_with_its_own_image() {
        // One image, one entry — faces printed on the same side store none of their own.
        assert_eq!(urls("normal", Some("top"), &[]), listed(&[(0, "top")]));
        assert_eq!(
            urls("split", Some("top"), &[None, None]),
            listed(&[(0, "top")])
        );
        // A double-sided card has no (or a blank) top-level image.
        for top in [None, Some("  ")] {
            assert_eq!(
                urls("transform", top, &[Some("front"), Some("back")]),
                listed(&[(0, "front"), (1, "back")])
            );
        }
        // A repeated URL is one image; a face index is the face's position, gaps kept.
        assert_eq!(
            urls("adventure", Some("top"), &[Some("top"), Some("top")]),
            listed(&[(0, "top")])
        );
        assert_eq!(
            urls("transform", None, &[None, Some("back")]),
            listed(&[(1, "back")])
        );
        // An art-series back identifies nothing.
        assert_eq!(
            urls("art_series", None, &[Some("front"), Some("blank")]),
            listed(&[(0, "front")])
        );
        // Nothing usable, or unreadable JSON.
        assert!(urls("normal", None, &[]).is_empty());
        assert!(face_small_urls(None, None, Some("[]".into())).is_empty());
        assert!(face_small_urls(None, None, Some("not json".into())).is_empty());
    }

    /// Insert a card with these images; returns its external id.
    async fn insert_faced_card(
        db: &DatabaseConnection,
        id: i32,
        top: Option<&str>,
        faces: Option<&str>,
    ) -> String {
        let model = card::Model {
            image_small: top.map(str::to_string),
            card_faces: faces.map(str::to_string),
            ..crate::test_support::card_model(id)
        };
        let external_id = model.external_id.clone();
        Card::insert(card::ActiveModel::from(model))
            .exec(db)
            .await
            .expect("insert card");
        external_id
    }

    async fn store(db: &DatabaseConnection, external_id: &str, face_index: i32, algo: i32) {
        upsert(
            db,
            "mtg",
            external_id,
            face_index,
            algo,
            &[1u8; PHASH_BYTES],
            "small",
            "src",
        )
        .await
        .expect("store fingerprint");
    }

    #[tokio::test]
    async fn pending_batch_backfills_only_the_missing_back_faces() {
        let db = crate::test_support::migrated_memory_db().await;
        const DFC: &str = r#"[{"image_small":"front"},{"image_small":"back"}]"#;
        let hashed = insert_faced_card(&db, 1, None, Some(DFC)).await;
        let single = insert_faced_card(&db, 2, Some("single"), None).await;
        let fresh = insert_faced_card(&db, 3, None, Some(DFC)).await;
        insert_faced_card(&db, 4, None, None).await; // no image at all
        // An index built when only fronts were hashed.
        store(&db, &hashed, 0, 1).await;
        store(&db, &single, 0, 1).await;

        let face = |id: &str, face_index, url: &str| PendingFace {
            external_id: id.into(),
            face_index,
            image_url: url.into(),
        };
        let batch = pending_batch(&db, "mtg", 1, 0, 10).await.unwrap();
        assert_eq!(
            batch.faces,
            vec![
                face(&hashed, 1, "back"),
                face(&fresh, 0, "front"),
                face(&fresh, 1, "back"),
            ]
        );
        assert_eq!(batch.last_id, Some(4), "an imageless card still advances");

        // Resumable by card id, and a stored back is never listed again.
        store(&db, &hashed, 1, 1).await;
        let batch = pending_batch(&db, "mtg", 1, 0, 2).await.unwrap();
        assert!(batch.faces.is_empty());
        assert_eq!(batch.last_id, Some(2));
        // An older algorithm's rows still count as missing.
        let batch = pending_batch(&db, "mtg", 2, 0, 1).await.unwrap();
        assert_eq!(batch.faces.len(), 2);
        // Done.
        assert!(
            pending_batch(&db, "mtg", 1, 4, 10)
                .await
                .unwrap()
                .last_id
                .is_none()
        );
    }

    #[tokio::test]
    async fn a_mirror_import_keeps_both_faces_of_a_printing() {
        let db = crate::test_support::migrated_memory_db().await;
        let mut back = [0u8; PHASH_BYTES];
        back[0] = 1;
        let origin = FingerprintIndex {
            entries: vec![
                IndexEntry {
                    game: "mtg".into(),
                    external_id: "dfc".into(),
                    face_index: 1,
                    hash: back,
                },
                entry("mtg", "dfc", [0xff; PHASH_BYTES]),
            ],
        };
        let payload = crate::catalog::fingerprint_sync::serialize(1, &origin.export_entries("mtg"));
        let parsed = crate::catalog::fingerprint_sync::parse(&payload).expect("parse");
        // Twice: a re-import replaces both rows rather than colliding with them.
        for _ in 0..2 {
            let rows = crate::catalog::fingerprint_sync::parse(&payload)
                .expect("parse")
                .rows;
            let written = replace_all(&db, "mtg", parsed.algo_version, "small", rows)
                .await
                .expect("import");
            assert_eq!(written, 2);
        }
        let index = load_index(&db, 1).await.expect("load");
        assert_eq!(index.len(), 2);
        let hits = index.nearest("mtg", &[back], 5);
        assert_eq!(hits.len(), 1);
        assert_eq!((hits[0].face_index, hits[0].distance), (1, 0));
    }

    #[test]
    fn hash_image_bytes_matches_the_raw_rgba_pipeline() {
        // Encode a small deterministic image to PNG, then confirm decoding + hashing it
        // yields the same hash as running phash_from_rgba on the raw pixels directly.
        let (w, h) = (48u32, 64u32);
        let mut buf = image::RgbaImage::new(w, h);
        for (x, y, px) in buf.enumerate_pixels_mut() {
            let v = ((x * 5 + y * 3) % 256) as u8;
            *px = image::Rgba([v, v, v, 255]);
        }
        let raw = buf.as_raw().clone();
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&raw, w, h, ExtendedColorType::Rgba8)
            .expect("encode png");

        let via_bytes = hash_image_bytes(&png).expect("decode + hash");
        let direct = phash_from_rgba(&raw, w as usize, h as usize);
        assert_eq!(via_bytes, direct);
    }

    #[test]
    fn hash_image_bytes_decodes_webp() {
        // The `small` slot is Scryfall's WebP `thumb` from 2027 on: a lossless WebP of the
        // same pixels must decode and hash exactly like the raw RGBA.
        let (w, h) = (48u32, 64u32);
        let mut buf = image::RgbaImage::new(w, h);
        for (x, y, px) in buf.enumerate_pixels_mut() {
            let v = ((x * 7 + y * 2) % 256) as u8;
            *px = image::Rgba([v, 255 - v, v / 2, 255]);
        }
        let raw = buf.as_raw().clone();
        let mut webp = Vec::new();
        image::codecs::webp::WebPEncoder::new_lossless(&mut webp)
            .write_image(&raw, w, h, ExtendedColorType::Rgba8)
            .expect("encode webp");
        assert_eq!(&webp[..4], b"RIFF");

        let via_bytes = hash_image_bytes(&webp).expect("webp decodes");
        assert_eq!(via_bytes, phash_from_rgba(&raw, w as usize, h as usize));
    }

    #[test]
    fn hash_image_bytes_rejects_non_image() {
        assert!(hash_image_bytes(b"not an image").is_none());
    }
}
