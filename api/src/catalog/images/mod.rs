//! Lazy, on-disk cache for card images.
//!
//! Card art is fetched from the upstream provider (Scryfall) the first time it
//! is requested, written to a directory, and served from disk thereafter — so
//! we never bulk-download the provider's entire image catalogue, yet every image
//! shown is persisted locally. Generic over `game`, so any TCG reuses it.
//!
//! In **CDN mode** (`cdn_mode`) the on-disk step is skipped entirely: the image
//! is fetched from upstream and streamed straight back without being persisted.
//! It is meant for deployments that sit behind a CDN which caches the immutable
//! image responses, so the origin needs no writable image directory and is only
//! hit on a CDN cache miss (see `CDN_MODE` in [`crate::config`]).
//!
//! **Negative cache:** not every id has an image upstream — the TCGplayer product
//! CDN, for one, `403`s the URL for a product with no art. Without memory the proxy
//! would re-fetch (and re-log, and 500) that dead URL on every single page view. So a
//! definitive upstream "not available" (a 4xx that isn't a rate-limit / timeout) is
//! remembered in-process for [`NEGATIVE_TTL`]: within that window the miss is served
//! straight from memory as [`ImageError::Unavailable`] without touching the provider,
//! and after it the proxy tries once more (the image may have appeared).
//!
//! **Object-storage store** (`IMAGE_BUCKET_*`): when a bucket is configured it *is* the
//! store — it takes precedence over both the disk directory and CDN mode, and `base_dir`
//! is never touched — so a deployment on ephemeral disk keeps every fetched asset across
//! redeploys and asks the provider for it once per image version. Same lazy flow, same
//! object identity as the disk layout; every bucket failure fails open to the provider. See
//! [`bucket`].
//!
//! **Image versions:** a Scryfall image URL ends in `?<epoch>` — the card's
//! `image_updated_at`, rewritten into the stored URL by every bulk sync — read by the one
//! [`image_version`] seam. The bucket and disk stores record the version a copy was fetched
//! for, and a copy strictly older than the current version is **refreshed lazily**, inside
//! the cache-or-fetch core, on a live view only (never a sweep: still not a bulk path).
//! **Every** refresh attempt that reached the provider — success or failure — is remembered
//! under its own negative-cache key ([`freshness::refresh_key`], never the asset's) for the
//! negative-cache window, so the provider is asked at most once per asset version per
//! window per process, and later views serve whatever the store holds: the refreshed copy
//! once it is written, the stale one otherwise (an old image beats none) — a failed refresh
//! or a failed store write therefore serves the stale copy until the window passes rather
//! than re-downloading per view, flagged [`CachedImage::stale`] so nothing derived from it is
//! kept under the new version. Unversioned URLs (TCGplayer products) and set icons never
//! refresh. See [`freshness`].

pub mod bucket;
mod disk;
mod freshness;
mod upstream_log;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use reqwest::{Client, StatusCode};
use tokio::sync::Semaphore;

pub use bucket::ImageBucket;
use disk::DiskCopy;

/// How long a "this asset isn't available upstream" result is remembered before the
/// proxy will ask the provider again — the negative-cache window (see the module docs).
/// Six hours: long enough that a dead URL isn't re-fetched on every view, short enough
/// that an image added later still shows up the same day, and aligned with the 6h
/// maintenance/sync cadence.
pub(crate) const NEGATIVE_TTL: Duration = Duration::from_secs(6 * 60 * 60);

/// Soft cap on distinct remembered failures. Reaching it triggers a lazy prune of
/// expired entries before the next insert, so scraping a whole catalog of imageless
/// ids can't grow the negative cache without bound.
const NEGATIVE_CACHE_CAP: usize = 8192;

#[derive(Debug, thiserror::Error)]
pub enum ImageError {
    /// The provider answered that this asset isn't available (a definitive 4xx such as
    /// `403`/`404`/`410`). Distinct from [`Http`](ImageError::Http): it's the asset that's
    /// missing, not the request that failed, so the caller returns a `404` (not a `5xx`)
    /// and it feeds the negative cache. Carries the upstream status for logging.
    #[error("image unavailable upstream: HTTP {0}")]
    Unavailable(StatusCode),
    #[error("image fetch failed: {0}")]
    Http(#[from] reqwest::Error),
    #[error("image cache io error: {0}")]
    Io(#[from] std::io::Error),
}

/// Bytes plus the MIME type to serve them with.
pub struct CachedImage {
    pub bytes: Vec<u8>,
    pub content_type: &'static str,
    /// The bytes are an **older** image version than the source URL asked for, served because
    /// the refresh failed (or recently did). Whoever derives something from them must not keep
    /// it under the URL: a later call may answer the current version.
    pub stale: bool,
}

/// Where the cache keeps the bytes it fetched (see the module docs). Precedence, decided
/// once at construction: a configured bucket → [`Bucket`](Self::Bucket); else `CDN_MODE`
/// → [`Passthrough`](Self::Passthrough); else [`Disk`](Self::Disk).
enum ImageStore {
    /// Files at `<base_dir>/<game>/<size>/<key>.<ext>` (the default).
    Disk(PathBuf),
    /// CDN mode: nothing is stored — fetch from upstream and return the bytes without
    /// reading or writing `base_dir`. For deployments fronted by a CDN that caches the
    /// immutable image responses.
    Passthrough,
    /// Objects at `<game>/<size>/<key>.<ext>` in an S3-compatible bucket.
    /// Shared (`Arc`), so a background upload task can own a handle; this also keeps the
    /// large client out of the enum's inline size.
    Bucket(Arc<ImageBucket>),
}

/// Lazy image cache: on disk at `<base_dir>/<game>/<size>/<key>.<ext>` by default, in an
/// object-storage bucket under the same relative key when one is configured, or nowhere
/// in CDN mode ([`ImageStore`]).
pub struct ImageCache {
    store: ImageStore,
    client: Client,
    /// Bounds concurrent upstream fetches so a burst of first-time views stays
    /// polite to the provider and bounded in memory.
    fetch_limit: Semaphore,
    /// How long a recorded failure is honoured before the asset is re-probed. Always
    /// [`NEGATIVE_TTL`] in production; a field (not the const directly) purely so tests can
    /// dial it down and exercise window expiry without waiting six hours.
    negative_ttl: Duration,
    /// Remembered "not available upstream" results, keyed by the asset's cache
    /// identity (`game/category/key.ext`) → the time it failed and the status seen.
    /// A fresh entry (within [`Self::negative_ttl`]) short-circuits the fetch. In-process
    /// only: a restart re-probes each dead URL once, which is fine.
    negative: Mutex<HashMap<String, (Instant, StatusCode)>>,
}

impl ImageCache {
    pub fn new(base_dir: PathBuf, client: Client, cdn_mode: bool) -> Self {
        Self::with_negative_ttl(base_dir, client, cdn_mode, NEGATIVE_TTL)
    }

    /// [`new`](Self::new) with an explicit negative-cache TTL — the seam the tests use to
    /// drive window expiry deterministically; production always passes [`NEGATIVE_TTL`].
    fn with_negative_ttl(
        base_dir: PathBuf,
        client: Client,
        cdn_mode: bool,
        negative_ttl: Duration,
    ) -> Self {
        Self {
            store: if cdn_mode {
                ImageStore::Passthrough
            } else {
                ImageStore::Disk(base_dir)
            },
            client,
            fetch_limit: Semaphore::new(8),
            negative_ttl,
            negative: Mutex::new(HashMap::new()),
        }
    }

    /// Make `bucket` the cache's store, overriding the disk directory and CDN mode alike
    /// (`None` leaves the store as [`new`](Self::new) chose it).
    pub fn with_bucket(mut self, bucket: Option<ImageBucket>) -> Self {
        if let Some(bucket) = bucket {
            self.store = ImageStore::Bucket(Arc::new(bucket));
        }
        self
    }

    /// The recorded status if `key` has a **fresh** negative-cache entry (failed within
    /// [`Self::negative_ttl`]), else `None`. A stale entry is treated as absent — the asset
    /// is re-probed — and swept on the next [`record_negative`](Self::record_negative).
    fn negative_hit(&self, key: &str) -> Option<StatusCode> {
        let cache = self.negative.lock().unwrap_or_else(|e| e.into_inner());
        cache
            .get(key)
            .filter(|(at, _)| at.elapsed() < self.negative_ttl)
            .map(|(_, status)| *status)
    }

    /// Remember that `key` was unavailable upstream so the next TTL window serves the miss
    /// from memory. Prunes expired entries first if the map has grown to
    /// [`NEGATIVE_CACHE_CAP`], keeping it bounded under a scrape of imageless ids.
    fn record_negative(&self, key: String, status: StatusCode) {
        let mut cache = self.negative.lock().unwrap_or_else(|e| e.into_inner());
        if cache.len() >= NEGATIVE_CACHE_CAP {
            cache.retain(|_, (at, _)| at.elapsed() < self.negative_ttl);
        }
        cache.insert(key, (Instant::now(), status));
    }

    /// Drop any remembered failure for `key` — called after a successful fetch so an
    /// asset that has since appeared upstream stops being reported as unavailable and
    /// its slot is reclaimed.
    fn clear_negative(&self, key: &str) {
        let mut cache = self.negative.lock().unwrap_or_else(|e| e.into_inner());
        cache.remove(key);
    }

    /// Return the cached card image for `(game, size, key)`, downloading it from
    /// `source_url` on a miss and persisting it first. `source_url` is resolved
    /// by the caller from trusted stored data, never from user input.
    ///
    /// The stored size slots are *semantic* sizes; the format is whatever the provider URL
    /// says, so the extension, `Content-Type` and cache identity (disk path, bucket key,
    /// negative-cache key) all come from [`image_format`] of `source_url` — never from
    /// `size`. The stored copy is refreshed when it is older than [`image_version`] of
    /// `source_url` (see the module docs).
    pub async fn get(
        &self,
        game: &str,
        size: &str,
        key: &str,
        source_url: &str,
    ) -> Result<CachedImage, ImageError> {
        let (ext, content_type) = image_format(source_url);
        let version = image_version(source_url);
        self.get_cached(game, size, key, ext, content_type, source_url, version)
            .await
    }

    /// Test seam: record that `source_url` (for `(game, size, key)`) is unavailable
    /// upstream, exactly as a definitive `4xx` from [`get`](Self::get) would — so handler
    /// tests can drive the negative cache without a reachable allow-listed host.
    #[cfg(test)]
    pub(crate) fn seed_unavailable(&self, game: &str, size: &str, key: &str, source_url: &str) {
        let (ext, _) = image_format(source_url);
        self.record_negative(cache_identity(game, size, key, ext), StatusCode::FORBIDDEN);
    }

    /// Test seam: record that refreshing the stored copy of `(game, size, key)` to the version
    /// `source_url` carries just failed, as a provider failure would — so [`get`](Self::get)
    /// serves a stale copy without a request.
    #[cfg(test)]
    pub(crate) fn seed_failed_refresh(&self, game: &str, size: &str, key: &str, source_url: &str) {
        let (ext, _) = image_format(source_url);
        let version = image_version(source_url).expect("a versioned URL");
        let identity = cache_identity(game, size, key, ext);
        self.record_negative(
            freshness::refresh_key(&identity, version),
            StatusCode::SERVICE_UNAVAILABLE,
        );
    }

    /// Test seam: forget [`seed_failed_refresh`](Self::seed_failed_refresh), as the end of the
    /// negative-cache window would.
    #[cfg(test)]
    pub(crate) fn forget_failures(&self) {
        self.negative
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }

    /// Return a cached SVG (e.g. a set icon) under `<base>/<game>/<category>/`,
    /// downloading it from `source_url` on a miss. Same caching guarantees as
    /// [`get`]; the bytes are served as `image/svg+xml`.
    ///
    /// Set icons are **unversioned** (never refreshed): the timestamp on a set-icon URL is
    /// not a reliable per-asset image version, and icons effectively never change.
    pub async fn get_svg(
        &self,
        game: &str,
        category: &str,
        key: &str,
        source_url: &str,
    ) -> Result<CachedImage, ImageError> {
        self.get_cached(
            game,
            category,
            key,
            "svg",
            "image/svg+xml",
            source_url,
            None,
        )
        .await
    }

    /// Core cache-or-fetch: serve `<base>/<game>/<category>/<key>.<ext>` from the store,
    /// downloading + persisting it on a miss, and refreshing a copy older than `version`
    /// (the current image version; `None` = never stale) on a hit.
    #[allow(clippy::too_many_arguments)]
    async fn get_cached(
        &self,
        game: &str,
        category: &str,
        key: &str,
        ext: &str,
        content_type: &'static str,
        source_url: &str,
        version: Option<u64>,
    ) -> Result<CachedImage, ImageError> {
        // The asset's cache identity, also the negative-cache key (matches the disk
        // layout so it's unique per game/size/key/ext; used in CDN mode too).
        let neg_key = cache_identity(game, category, key, ext);

        let base_dir = match &self.store {
            // A bucket is the store: never touch `base_dir` (the object key is the cache
            // identity above).
            ImageStore::Bucket(bucket) => {
                return self
                    .get_via_bucket(bucket, &neg_key, content_type, source_url, version)
                    .await;
            }
            // CDN mode: never touch `base_dir`. A fronting CDN caches the immutable
            // response, so fetch straight from upstream and stream the bytes through.
            ImageStore::Passthrough => {
                if let Some(status) = self.negative_hit(&neg_key) {
                    return Err(ImageError::Unavailable(status));
                }
                let _permit = self.fetch_limit.acquire().await.ok();
                let bytes = self.fetch_tracked(&neg_key, source_url).await?;
                return Ok(CachedImage {
                    bytes,
                    content_type,
                    stale: false,
                });
            }
            ImageStore::Disk(base_dir) => base_dir,
        };

        // Sanitise every path segment defensively against traversal.
        let dir = base_dir.join(sanitize(game)).join(sanitize(category));
        let stem = sanitize(key);
        let path = dir.join(format!("{stem}.{ext}"));
        let serve = |bytes, stale| CachedImage {
            bytes,
            content_type,
            stale,
        };

        match disk::read(&path, version).await {
            Some(DiskCopy::Fresh(bytes)) => return Ok(serve(bytes, false)),
            Some(DiskCopy::Stale { bytes, current }) => {
                let slot = DiskSlot {
                    dir: &dir,
                    path: &path,
                    stem: &stem,
                    ext,
                };
                let (bytes, stale) = self
                    .refresh_on_disk(slot, &neg_key, current, source_url, bytes)
                    .await;
                return Ok(serve(bytes, stale));
            }
            None => {}
        }

        // A recent upstream "not available" short-circuits before we hit the provider
        // again — the whole point of the negative cache (see the module docs).
        if let Some(status) = self.negative_hit(&neg_key) {
            return Err(ImageError::Unavailable(status));
        }

        // Bound concurrent upstream fetches. A closed semaphore (never expected)
        // degrades to proceeding without the limit rather than failing.
        let _permit = self.fetch_limit.acquire().await.ok();

        // Re-check: another task may have populated the cache — or recorded a failure —
        // while we waited on the permit. Only a fresh copy ends the miss here.
        if let Some(DiskCopy::Fresh(bytes)) = disk::read(&path, version).await {
            return Ok(serve(bytes, false));
        }
        if let Some(status) = self.negative_hit(&neg_key) {
            return Err(ImageError::Unavailable(status));
        }

        let bytes = self.fetch_tracked(&neg_key, source_url).await?;

        // If the rename lost to a concurrent fetch, reuse the winner's file.
        if let Err(err) = disk::publish(&dir, &path, &stem, ext, &bytes, version).await {
            return match disk::read(&path, version).await {
                Some(DiskCopy::Fresh(existing)) => Ok(serve(existing, false)),
                Some(DiskCopy::Stale { bytes, .. }) => Ok(serve(bytes, true)),
                None => Err(err.into()),
            };
        }
        Ok(serve(bytes, false))
    }

    /// Disk-store refresh of a copy older than `current` (see the module docs): under the
    /// `fetch_limit` permit, download through [`fetch_tracked`](Self::fetch_tracked) keyed by
    /// [`freshness::refresh_key`] and overwrite the file (temp + rename, marked with
    /// `current`). Returns the bytes to serve and whether they are the stale ones — the new
    /// ones, or `stale` when the refresh is negatively cached or fails in any way. Re-checks after the permit: another task
    /// may have just refreshed it.
    async fn refresh_on_disk(
        &self,
        slot: DiskSlot<'_>,
        identity: &str,
        current: u64,
        source_url: &str,
        stale: Vec<u8>,
    ) -> (Vec<u8>, bool) {
        let refresh_key = freshness::refresh_key(identity, current);
        if self.negative_hit(&refresh_key).is_some() {
            return (stale, true);
        }
        let _permit = self.fetch_limit.acquire().await.ok();
        if let Some(DiskCopy::Fresh(bytes)) = disk::read(slot.path, Some(current)).await {
            return (bytes, false);
        }
        if self.negative_hit(&refresh_key).is_some() {
            return (stale, true);
        }
        let Some(fresh) = self.fetch_refresh(&refresh_key, source_url).await else {
            return (stale, true);
        };
        let written = disk::publish(
            slot.dir,
            slot.path,
            slot.stem,
            slot.ext,
            &fresh,
            Some(current),
        );
        if let Err(err) = written.await {
            // Bounded to once per asset version per window by the refresh marker.
            tracing::warn!(
                identity,
                error = %err,
                "image refresh could not be written to disk; serving it anyway (the stale \
                 file is served until the negative-cache window passes)"
            );
        }
        (fresh, false)
    }

    /// Download a refreshed copy through [`fetch_tracked`](Self::fetch_tracked) under the
    /// refresh's own negative-cache key (the **caller holds** the `fetch_limit` permit).
    /// `None` — serve the stale copy — on any failure, transient or definitive, and on an
    /// empty 2xx body, which must never overwrite a good copy.
    ///
    /// Whatever the outcome, the attempt is then remembered under `refresh_key` for the
    /// negative-cache window (both stores check it before asking the provider), so one
    /// (asset, version) costs at most one provider request per window per process — even
    /// when the provider is failing transiently, answers empty, or the store write that
    /// follows never lands. This runs after `fetch_tracked`, which clears the key on success.
    /// The recorded status is only ever tested for presence on a refresh key (a refresh hit
    /// serves the stored copy, never an error): the refusal's own status for a definitive
    /// `4xx`, `503` for a transient failure, `204` for an empty body, `200` for a success.
    /// Refresh markers share the negative map and its [`NEGATIVE_CACHE_CAP`] prune bound.
    async fn fetch_refresh(&self, refresh_key: &str, source_url: &str) -> Option<Vec<u8>> {
        let (marker, fresh) = match self.fetch_tracked(refresh_key, source_url).await {
            Ok(bytes) if !bytes.is_empty() => (StatusCode::OK, Some(bytes)),
            Ok(_) => {
                tracing::debug!(
                    key = refresh_key,
                    "image refresh got an empty body; serving the stored copy"
                );
                (StatusCode::NO_CONTENT, None)
            }
            Err(err) => {
                tracing::debug!(
                    key = refresh_key,
                    error = %err,
                    "image refresh failed; serving the stored copy"
                );
                let marker = match err {
                    ImageError::Unavailable(status) => status,
                    _ => StatusCode::SERVICE_UNAVAILABLE,
                };
                (marker, None)
            }
        };
        self.record_negative(refresh_key.to_string(), marker);
        fresh
    }

    /// Bucket-store flow: negative cache → bucket GET → on a miss, download from the
    /// provider (under the `fetch_limit` permit, through [`fetch_tracked`](Self::fetch_tracked)
    /// so the negative cache behaves exactly as on the other stores) → serve, with the PUT
    /// sent in a background task. A hit older than `version` is refreshed the same way
    /// (see [`refresh_from_provider`](Self::refresh_from_provider)), serving the stale bytes
    /// if that fails. Every bucket failure fails open (see [`bucket`]); nothing is written
    /// unless the provider answered 2xx with a non-empty body.
    async fn get_via_bucket(
        &self,
        bucket: &Arc<ImageBucket>,
        object_key: &str,
        content_type: &'static str,
        source_url: &str,
        version: Option<u64>,
    ) -> Result<CachedImage, ImageError> {
        if let Some(status) = self.negative_hit(object_key) {
            return Err(ImageError::Unavailable(status));
        }
        if let Some(object) = bucket.get(&self.client, object_key).await {
            let stale = version.filter(|_| freshness::object_is_stale(version, object.version));
            let Some(current) = stale else {
                return Ok(CachedImage {
                    bytes: object.bytes,
                    content_type,
                    stale: false,
                });
            };
            let (bytes, stale) = match self
                .refresh_from_provider(object_key, current, source_url)
                .await
            {
                Some(fresh) => {
                    self.spawn_put(bucket, object_key, content_type, &fresh, Some(current));
                    (fresh, false)
                }
                None => (object.bytes, true),
            };
            return Ok(CachedImage {
                bytes,
                content_type,
                stale,
            });
        }

        let permit = self.fetch_limit.acquire().await.ok();
        // Unlike the disk path, the bucket is deliberately NOT re-probed after the permit:
        // that would add a second round-trip to every miss just to dedupe a rare race. Two
        // simultaneous misses may both download and both PUT the same bytes — idempotent,
        // and cheaper. The in-memory negative re-check is free, so it stays.
        if let Some(status) = self.negative_hit(object_key) {
            return Err(ImageError::Unavailable(status));
        }
        let bytes = self.fetch_tracked(object_key, source_url).await?;
        // The permit is provider politeness; the upload goes to our own store.
        drop(permit);

        if !bytes.is_empty() {
            self.spawn_put(bucket, object_key, content_type, &bytes, version);
        }
        Ok(CachedImage {
            bytes,
            content_type,
            stale: false,
        })
    }

    /// Bucket-store refresh of an object older than `current`: the refresh's own negative
    /// key ([`freshness::refresh_key`]) is checked before and after taking the
    /// `fetch_limit` permit, then [`fetch_refresh`](Self::fetch_refresh). `None` = serve the
    /// stale object. Like a miss, the bucket itself is not re-probed after the permit.
    async fn refresh_from_provider(
        &self,
        identity: &str,
        current: u64,
        source_url: &str,
    ) -> Option<Vec<u8>> {
        let refresh_key = freshness::refresh_key(identity, current);
        if self.negative_hit(&refresh_key).is_some() {
            return None;
        }
        let _permit = self.fetch_limit.acquire().await.ok();
        if self.negative_hit(&refresh_key).is_some() {
            return None;
        }
        self.fetch_refresh(&refresh_key, source_url).await
    }

    /// Upload `bytes` (never empty) under `object_key`, recording `version`, in the
    /// background: the response never waits on our own store (a slow or hung bucket would
    /// otherwise hold every first view for the request timeout). The task owns a copy of
    /// the (small) image; a failure is logged inside `put`.
    fn spawn_put(
        &self,
        bucket: &Arc<ImageBucket>,
        object_key: &str,
        content_type: &'static str,
        bytes: &[u8],
        version: Option<u64>,
    ) {
        let bucket = Arc::clone(bucket);
        let client = self.client.clone();
        let key = object_key.to_string();
        let upload = bytes.to_vec();
        tokio::spawn(async move {
            bucket
                .put(&client, &key, content_type, &upload, version)
                .await;
        });
    }

    /// [`download`](Self::download), then reflect the outcome into the negative cache:
    /// a definitive [`Unavailable`](ImageError::Unavailable) is recorded (so the miss is
    /// served from memory for the next [`NEGATIVE_TTL`]), a success clears any prior
    /// failure, and a transient [`Http`](ImageError::Http) error is left un-cached so it
    /// retries next time. The **caller holds** the `fetch_limit` permit around this.
    ///
    /// A definitive `4xx` is logged here, with the diagnostics captured from the response
    /// (see [`upstream_log`]) — once per actual provider request, so a negative-cache hit
    /// (which never reaches this) stays silent.
    async fn fetch_tracked(&self, neg_key: &str, source_url: &str) -> Result<Vec<u8>, ImageError> {
        match self.download_detailed(source_url, true).await {
            Ok(bytes) => {
                self.clear_negative(neg_key);
                Ok(bytes)
            }
            Err((err, detail)) => {
                if let ImageError::Unavailable(status) = &err {
                    if let Some(detail) = detail {
                        detail.log();
                    }
                    self.record_negative(neg_key.to_string(), *status);
                }
                Err(err)
            }
        }
    }

    /// Fetch an image's raw bytes from an **allow-listed** provider CDN without ever
    /// touching the cache's store (disk or bucket, read or write) — used by the fingerprint
    /// build to hash-and-discard each card image, so it never persists the (hundreds-of-MB)
    /// catalogue: writing it to the bucket would be the bulk image path the invariants forbid.
    /// Shares the live-view politeness budget (the `fetch_limit` semaphore) and the
    /// same host allow-list as the image proxy, so a bad stored URL can't turn the
    /// build into an SSRF. Errors mirror [`download`]: a definitive 4xx is
    /// [`Unavailable`](ImageError::Unavailable), a transient failure is
    /// [`Http`](ImageError::Http). A non-allow-listed host is refused as `Unavailable`.
    pub async fn fetch_bytes(&self, source_url: &str) -> Result<Vec<u8>, ImageError> {
        if !is_allowed_image_url(source_url) {
            return Err(ImageError::Unavailable(StatusCode::FORBIDDEN));
        }
        let _permit = self.fetch_limit.acquire().await.ok();
        self.download(source_url).await
    }

    /// Raw upstream GET of `source_url`, returning the body bytes. Shared by the
    /// on-disk cache-miss path and CDN mode (which never persists the result).
    /// The **caller holds** the `fetch_limit` permit around this (each call site
    /// acquires it once), so this must not re-acquire it — doing so would let the
    /// disk path hold its outer permit while blocking on an inner one and deadlock
    /// the semaphore. `source_url` is resolved from trusted stored data, never
    /// from user input.
    ///
    /// Only a `2xx` body is ever returned. A `4xx` that means the asset simply isn't there
    /// — anything client-side except a rate-limit (`429`) or timeout (`408`), which are
    /// transient and worth retrying — maps to [`ImageError::Unavailable`] so the caller can
    /// 404 it and cache the miss. So does any other non-2xx, non-error answer (a `3xx`
    /// above all): redirects are disabled on this client, so a redirect is a definitive
    /// "not here" and its body (an HTML stub) must never be served, stored or uploaded as
    /// an image. `5xx`, `429` and `408` stay an [`ImageError::Http`] and are retried on the
    /// next request.
    async fn download(&self, source_url: &str) -> Result<Vec<u8>, ImageError> {
        self.download_detailed(source_url, false)
            .await
            .map_err(|(err, _)| err)
    }

    /// [`download`](Self::download), optionally capturing an
    /// [`UnavailableDetail`](upstream_log::UnavailableDetail) alongside an
    /// [`Unavailable`](ImageError::Unavailable) (`capture_detail`; the proxy's path does,
    /// the fingerprint build's hash-and-discard path doesn't).
    async fn download_detailed(
        &self,
        source_url: &str,
        capture_detail: bool,
    ) -> Result<Vec<u8>, (ImageError, Option<upstream_log::UnavailableDetail>)> {
        let response = self
            .client
            .get(source_url)
            .send()
            .await
            .map_err(|err| (err.into(), None))?;
        let status = response.status();
        let transient = status.is_server_error()
            || status == StatusCode::TOO_MANY_REQUESTS
            || status == StatusCode::REQUEST_TIMEOUT;
        if !status.is_success() && !transient {
            // Decide the log level before touching the body: a routine refusal whose debug
            // line nobody would see skips the (bounded) snippet read entirely.
            let detail = if capture_detail && upstream_log::wants_detail(source_url, status) {
                Some(upstream_log::UnavailableDetail::capture(source_url, response).await)
            } else {
                None
            };
            return Err((ImageError::Unavailable(status), detail));
        }
        let body =
            async { Ok::<_, ImageError>(response.error_for_status()?.bytes().await?.to_vec()) };
        body.await.map_err(|err| (err, None))
    }
}

/// Whether the image fetchers may retrieve a URL: HTTPS on a known provider CDN
/// (Scryfall for card art / set icons, the TCGplayer CDN for sealed-product images).
/// Stored/derived image URLs all come from those providers; this guards every outbound
/// image fetch — the proxy handler ([`crate::handlers::catalog`] re-exports it) and the
/// fingerprint build's [`ImageCache::fetch_bytes`] — against a bad value ever turning a
/// fetch into an SSRF.
pub(crate) fn is_allowed_image_url(url: &str) -> bool {
    match reqwest::Url::parse(url) {
        Ok(parsed) => {
            parsed.scheme() == "https"
                && parsed.host_str().is_some_and(|host| {
                    host == "scryfall.io"
                        || host.ends_with(".scryfall.io")
                        || host == "tcgplayer-cdn.tcgplayer.com"
                })
        }
        Err(_) => false,
    }
}

/// The cache extension and `Content-Type` for a raster image, from the extension of the
/// URL's **path** (the `?<timestamp>` query Scryfall appends is ignored here — it is the
/// [`image_version`]; case-insensitive):
/// `.webp` → WebP, `.png` → PNG, anything else (`.jpg`, `.jpeg`, none, unparseable) → JPEG —
/// the historical default, so product images and pre-WebP card URLs are unchanged.
pub(crate) fn image_format(url: &str) -> (&'static str, &'static str) {
    let ext = reqwest::Url::parse(url).ok().and_then(|parsed| {
        let file = parsed.path_segments()?.next_back()?.to_string();
        let (_, ext) = file.rsplit_once('.')?;
        Some(ext.to_ascii_lowercase())
    });
    match ext.as_deref() {
        Some("webp") => ("webp", "image/webp"),
        Some("png") => ("png", "image/png"),
        _ => ("jpg", "image/jpeg"),
    }
}

/// The image version a source URL carries: Scryfall appends `?<unix-epoch-seconds>` — the
/// card's `image_updated_at` — to every image URL, so `Some(n)` iff the URL parses and its
/// **whole** query is a non-empty run of ASCII digits fitting a `u64`; anything else
/// (no query, `?a=1`, an empty query, overflow, unparseable — a TCGplayer product URL)
/// → `None`, which never makes a stored copy stale. The one seam reading it.
pub(crate) fn image_version(url: &str) -> Option<u64> {
    let parsed = reqwest::Url::parse(url).ok()?;
    freshness::parse_epoch(parsed.query()?)
}

/// Where a disk-store asset lives: its directory, final path, and the sanitised key and
/// extension that name its temp file.
struct DiskSlot<'a> {
    dir: &'a Path,
    path: &'a Path,
    stem: &'a str,
    ext: &'a str,
}

/// An asset's cache identity — the disk path under `base_dir`, the bucket object key and
/// the negative-cache key alike: `<game>/<category>/<key>.<ext>`, every segment sanitised.
fn cache_identity(game: &str, category: &str, key: &str, ext: &str) -> String {
    format!(
        "{}/{}/{}.{ext}",
        sanitize(game),
        sanitize(category),
        sanitize(key)
    )
}

/// Reduce a path segment to a safe `[a-z0-9_-]` form, preventing traversal.
fn sanitize(input: &str) -> String {
    input
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect()
}

#[cfg(test)]
mod bucket_tests;

#[cfg(test)]
mod freshness_tests;

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    use reqwest::{Client, StatusCode};

    use super::{ImageCache, ImageError, sanitize};

    /// A fresh, not-yet-created temp directory unique per call (so concurrent
    /// tests never share a cache root).
    pub(super) fn unique_tmp_dir(tag: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!("tcglense-img-{tag}-{}-{n}", std::process::id()))
    }

    /// Spawn a throwaway HTTP server on a random loopback port that answers every
    /// path with `body`. Returns its address; the task is cancelled when the test's
    /// runtime is dropped.
    async fn spawn_image_server(body: Vec<u8>) -> SocketAddr {
        let app = axum::Router::new().fallback(move || {
            let body = body.clone();
            async move { body }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind test image server");
        let addr = listener.local_addr().expect("test server addr");
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        addr
    }

    /// Spawn a throwaway HTTP server that answers the first `fail_count` requests with
    /// `fail_status` (empty body) and every request after that with `200` + `body`.
    /// Returns its address and the shared hit counter, so a test can both drive the
    /// failure→success transition and assert how many times upstream was actually
    /// reached — proving the negative cache did (or didn't) short-circuit the fetch.
    pub(super) async fn spawn_counting_server(
        fail_status: u16,
        fail_count: u64,
        body: Vec<u8>,
    ) -> (SocketAddr, Arc<AtomicU64>) {
        let hits = Arc::new(AtomicU64::new(0));
        let counter = hits.clone();
        let app = axum::Router::new().fallback(move || {
            let body = body.clone();
            let counter = counter.clone();
            async move {
                let n = counter.fetch_add(1, Ordering::SeqCst);
                if n < fail_count {
                    let status =
                        axum::http::StatusCode::from_u16(fail_status).expect("valid status");
                    (status, Vec::new())
                } else {
                    (axum::http::StatusCode::OK, body.clone())
                }
            }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind test image server");
        let addr = listener.local_addr().expect("test server addr");
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        (addr, hits)
    }

    /// A client configured like production's `image_http`: redirects disabled.
    pub(super) fn no_redirect_client() -> Client {
        Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("no-redirect client")
    }

    /// Spawn a server answering every request `302` with a `Location` and a non-empty
    /// body, counting hits — the shape a provider redirect takes on our no-redirect client.
    pub(super) async fn spawn_redirect_server() -> (SocketAddr, Arc<AtomicU64>) {
        let hits = Arc::new(AtomicU64::new(0));
        let counter = hits.clone();
        let app = axum::Router::new().fallback(move || {
            let counter = counter.clone();
            async move {
                counter.fetch_add(1, Ordering::SeqCst);
                (
                    axum::http::StatusCode::FOUND,
                    [(axum::http::header::LOCATION, "https://elsewhere.example/x")],
                    "<html>moved</html>",
                )
            }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind redirect server");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        (addr, hits)
    }

    #[tokio::test]
    async fn an_upstream_redirect_is_unavailable_and_never_persisted() {
        let (addr, hits) = spawn_redirect_server().await;
        let dir = unique_tmp_dir("redirect");
        let cache = ImageCache::new(dir.clone(), no_redirect_client(), false);
        let url = format!("http://{addr}/moved.jpg");

        for _ in 0..2 {
            let out = cache.get("mtg", "normal", "moved", &url).await;
            assert!(matches!(out, Err(ImageError::Unavailable(s)) if s == StatusCode::FOUND));
        }
        assert_eq!(hits.load(Ordering::SeqCst), 1, "a 3xx is negatively cached");
        assert!(!dir.exists(), "a redirect body is never written to disk");
    }

    #[tokio::test]
    async fn unavailable_upstream_is_negatively_cached() {
        // A product with no CDN art 403s every time. The first request records the miss;
        // the second is served from the negative cache without touching upstream again.
        let (addr, hits) = spawn_counting_server(403, u64::MAX, Vec::new()).await;
        let dir = unique_tmp_dir("neg-403");
        let cache = ImageCache::new(dir.clone(), Client::new(), false);
        let url = format!("http://{addr}/missing.jpg");

        let first = cache.get("products", "normal", "404id", &url).await;
        assert!(matches!(first, Err(ImageError::Unavailable(s)) if s == StatusCode::FORBIDDEN));

        let second = cache.get("products", "normal", "404id", &url).await;
        assert!(matches!(second, Err(ImageError::Unavailable(s)) if s == StatusCode::FORBIDDEN));

        assert_eq!(
            hits.load(Ordering::SeqCst),
            1,
            "the second request must be served from the negative cache, not re-fetched"
        );
        assert!(
            !dir.exists(),
            "a failed fetch must not create the cache dir"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn cdn_mode_negatively_caches_unavailable() {
        // The negative cache spares the origin in CDN mode too — a fronting CDN won't
        // cache a 403, so without it every miss would re-hit upstream.
        let (addr, hits) = spawn_counting_server(403, u64::MAX, Vec::new()).await;
        let dir = unique_tmp_dir("neg-cdn");
        let cache = ImageCache::new(dir.clone(), Client::new(), true);
        let url = format!("http://{addr}/missing.jpg");

        for _ in 0..2 {
            let out = cache.get("products", "normal", "404id", &url).await;
            assert!(matches!(out, Err(ImageError::Unavailable(_))));
        }
        assert_eq!(
            hits.load(Ordering::SeqCst),
            1,
            "cdn mode must serve the repeat miss from memory"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn server_error_is_not_negatively_cached() {
        // A 5xx is transient, not "no image": it must NOT be cached, so a retry that
        // finds the image now available (200) succeeds and persists it.
        let (addr, hits) = spawn_counting_server(500, 1, b"NOW-OK".to_vec()).await;
        let dir = unique_tmp_dir("neg-500");
        let cache = ImageCache::new(dir.clone(), Client::new(), false);
        let url = format!("http://{addr}/flaky.jpg");

        let first = cache.get("mtg", "normal", "flaky", &url).await;
        assert!(
            matches!(first, Err(ImageError::Http(_))),
            "a 5xx is a transient Http error, never Unavailable"
        );

        let second = cache
            .get("mtg", "normal", "flaky", &url)
            .await
            .expect("a retry after a 5xx must reach upstream again");
        assert_eq!(second.bytes, b"NOW-OK");
        assert_eq!(
            hits.load(Ordering::SeqCst),
            2,
            "a 5xx must be retried, not cached as unavailable"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn rate_limit_is_not_negatively_cached() {
        // A 429 means "back off", not "no image" — it stays a retryable Http error and is
        // never negatively cached (else a rate-limited asset would 404 for the whole TTL).
        let (addr, hits) = spawn_counting_server(429, 1, b"NOW-OK".to_vec()).await;
        let dir = unique_tmp_dir("neg-429");
        let cache = ImageCache::new(dir.clone(), Client::new(), false);
        let url = format!("http://{addr}/limited.jpg");

        let first = cache.get("mtg", "normal", "limited", &url).await;
        assert!(
            matches!(first, Err(ImageError::Http(_))),
            "a 429 is transient, not Unavailable"
        );

        let second = cache
            .get("mtg", "normal", "limited", &url)
            .await
            .expect("a 429 must be retried, not cached as unavailable");
        assert_eq!(second.bytes, b"NOW-OK");
        assert_eq!(hits.load(Ordering::SeqCst), 2);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn request_timeout_is_not_negatively_cached() {
        // A 408 is the other transient client error excluded from the negative cache (like
        // 429): it stays a retryable Http error, so a timing-out asset isn't 404'd for 6h.
        let (addr, hits) = spawn_counting_server(408, 1, b"NOW-OK".to_vec()).await;
        let dir = unique_tmp_dir("neg-408");
        let cache = ImageCache::new(dir.clone(), Client::new(), false);
        let url = format!("http://{addr}/slow.jpg");

        let first = cache.get("mtg", "normal", "slow", &url).await;
        assert!(
            matches!(first, Err(ImageError::Http(_))),
            "a 408 is transient, not Unavailable"
        );

        let second = cache
            .get("mtg", "normal", "slow", &url)
            .await
            .expect("a 408 must be retried, not cached as unavailable");
        assert_eq!(second.bytes, b"NOW-OK");
        assert_eq!(hits.load(Ordering::SeqCst), 2);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn stale_negative_entry_is_reprobed_after_ttl() {
        // The "minimum time to try again" (issue #214): a failure is honoured only for the
        // TTL window, after which the dead URL is probed once more — and if the image has
        // since appeared, it succeeds and is cached normally. Driven with a tiny injected
        // TTL so the test doesn't wait the production six hours.
        let (addr, hits) = spawn_counting_server(403, 1, b"NOW-OK".to_vec()).await;
        let dir = unique_tmp_dir("neg-ttl");
        let cache = ImageCache::with_negative_ttl(
            dir.clone(),
            Client::new(),
            false,
            Duration::from_millis(30),
        );
        let url = format!("http://{addr}/appears-later.jpg");

        let first = cache.get("products", "normal", "later", &url).await;
        assert!(matches!(first, Err(ImageError::Unavailable(_))));
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // Past the window, the proxy tries again; the image now exists, so the re-probe
        // succeeds (hits==2 proves the stale entry was NOT served from memory) and persists.
        tokio::time::sleep(Duration::from_millis(120)).await;
        let served = cache
            .get("products", "normal", "later", &url)
            .await
            .expect("a stale negative entry must be re-probed after the TTL");
        assert_eq!(served.bytes, b"NOW-OK");
        assert_eq!(
            hits.load(Ordering::SeqCst),
            2,
            "re-probe must reach upstream again"
        );

        // The now-successful fetch was persisted like any other (served from disk, upstream
        // gone), confirming the re-probe path joins the normal cache flow.
        let disk = cache
            .get("products", "normal", "later", "http://127.0.0.1:1/gone")
            .await
            .expect("re-probed image should now serve from disk");
        assert_eq!(disk.bytes, b"NOW-OK");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn cdn_mode_serves_upstream_without_touching_disk() {
        let addr = spawn_image_server(b"CDN-IMAGE-BYTES".to_vec()).await;
        let dir = unique_tmp_dir("cdn-skip");
        let cache = ImageCache::new(dir.clone(), Client::new(), true);

        let url = format!("http://{addr}/img.jpg");
        let image = cache
            .get("mtg", "normal", "abc", &url)
            .await
            .expect("cdn-mode fetch");

        assert_eq!(image.bytes, b"CDN-IMAGE-BYTES");
        assert_eq!(image.content_type, "image/jpeg");
        // The whole point of CDN mode: nothing is persisted — the cache root is
        // never even created.
        assert!(!dir.exists(), "cdn mode must not write to the image dir");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn normal_mode_persists_and_then_serves_from_disk() {
        let addr = spawn_image_server(b"DISK-IMAGE-BYTES".to_vec()).await;
        let dir = unique_tmp_dir("disk-write");
        let cache = ImageCache::new(dir.clone(), Client::new(), false);

        let url = format!("http://{addr}/img.jpg");
        let image = cache
            .get("mtg", "normal", "abc", &url)
            .await
            .expect("first fetch");
        assert_eq!(image.bytes, b"DISK-IMAGE-BYTES");

        // The download was written to disk at the sanitised path.
        let path = dir.join("mtg").join("normal").join("abc.jpg");
        assert!(path.exists(), "normal mode must persist the download");

        // A second read is served from disk — proven by pointing at an
        // unreachable upstream and still getting the cached bytes back.
        let served = cache
            .get("mtg", "normal", "abc", "http://127.0.0.1:1/gone")
            .await
            .expect("disk cache hit");
        assert_eq!(served.bytes, b"DISK-IMAGE-BYTES");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn image_format_follows_the_url_path_extension() {
        use super::image_format;
        let webp = ("webp", "image/webp");
        let png = ("png", "image/png");
        let jpg = ("jpg", "image/jpeg");
        assert_eq!(
            image_format("https://cards.scryfall.io/thumb/front/0/0/abc.webp?1783922244"),
            webp
        );
        assert_eq!(
            image_format("https://cards.scryfall.io/png/front/0/0/abc.png?17"),
            png
        );
        assert_eq!(
            image_format("https://cards.scryfall.io/normal/front/0/0/abc.jpg?17"),
            jpg
        );
        assert_eq!(
            image_format("https://x.scryfall.io/a/B.WEBP"),
            webp,
            "case-insensitive"
        );
        assert_eq!(image_format("https://x.scryfall.io/a/b.jpeg"), jpg);
        assert_eq!(
            image_format("https://x.scryfall.io/a/noext"),
            jpg,
            "no extension"
        );
        assert_eq!(
            image_format("https://x.scryfall.io/a.webp/b"),
            jpg,
            "last segment only"
        );
        assert_eq!(
            image_format("https://x.scryfall.io/a/b.jpg?f=x.webp"),
            jpg,
            "query ignored"
        );
        assert_eq!(image_format("not a url"), jpg);
        assert_eq!(
            image_format("https://tcgplayer-cdn.tcgplayer.com/product/1_in_1000x1000.jpg"),
            jpg,
            "product images unchanged"
        );
    }

    #[test]
    fn image_version_is_the_whole_numeric_query() {
        use super::image_version;
        assert_eq!(
            image_version("https://cards.scryfall.io/large/front/9/2/920f.jpg?1796326857"),
            Some(1_796_326_857)
        );
        assert_eq!(
            image_version("https://cards.scryfall.io/large/front/9/2/920f.jpg"),
            None,
            "no query"
        );
        assert_eq!(image_version("https://x.scryfall.io/a.jpg?"), None, "empty");
        assert_eq!(image_version("https://x.scryfall.io/a.jpg?a=1"), None);
        assert_eq!(image_version("https://x.scryfall.io/a.jpg?17&x=1"), None);
        assert_eq!(image_version("https://x.scryfall.io/a.jpg?+17"), None);
        assert_eq!(
            image_version("https://x.scryfall.io/a.jpg?99999999999999999999"),
            None,
            "overflow"
        );
        assert_eq!(image_version("not a url?17"), None, "unparseable");
        assert_eq!(
            image_version("https://tcgplayer-cdn.tcgplayer.com/product/1_in_1000x1000.jpg"),
            None,
            "product images carry no version"
        );
    }

    #[tokio::test]
    async fn a_webp_source_is_cached_and_served_as_webp() {
        let addr = spawn_image_server(b"RIFF-WEBP".to_vec()).await;
        let dir = unique_tmp_dir("webp");
        let cache = ImageCache::new(dir.clone(), Client::new(), false);
        let url = format!("http://{addr}/thumb/front/a/b/abc.webp?1783922244");

        let image = cache.get("mtg", "small", "abc", &url).await.expect("fetch");
        assert_eq!(image.content_type, "image/webp");
        assert!(dir.join("mtg").join("small").join("abc.webp").exists());
        assert!(!dir.join("mtg").join("small").join("abc.jpg").exists());

        let served = cache
            .get("mtg", "small", "abc", "http://127.0.0.1:1/gone/abc.webp")
            .await
            .expect("disk hit");
        assert_eq!(served.bytes, b"RIFF-WEBP");
        assert_eq!(served.content_type, "image/webp");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sanitize_blocks_traversal_and_lowercases() {
        assert_eq!(sanitize("../../etc/passwd"), "______etc_passwd");
        assert_eq!(sanitize("AbC-123_x"), "abc-123_x");
        assert_eq!(sanitize("a/b"), "a_b");
    }

    #[test]
    fn sanitize_neutralizes_more_traversal_vectors() {
        // Windows separators, drive letters, leading slashes and NUL bytes all
        // collapse to '_', so a crafted game/size/key can never escape the cache
        // directory regardless of host OS path semantics.
        assert_eq!(sanitize("/etc/shadow"), "_etc_shadow");
        assert_eq!(sanitize("..\\..\\windows"), "______windows");
        assert_eq!(sanitize("C:\\Win"), "c__win");
        assert_eq!(sanitize("a\0b"), "a_b");
        // The output alphabet is strictly [a-z0-9_-]; no separator survives.
        let cleaned = sanitize("../foo/./bar%2e%2e");
        assert!(
            cleaned
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-'),
            "unexpected char in {cleaned}"
        );
    }
}
