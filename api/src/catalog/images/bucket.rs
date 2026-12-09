//! The optional S3-compatible object-storage store behind the lazy image cache
//! (`IMAGE_BUCKET_*`, see [`crate::config::ImageBucketConfig`]).
//!
//! When configured, the bucket replaces the on-disk directory as the cache's store, so a
//! deployment on ephemeral disk (DigitalOcean App Platform) still fetches each asset from
//! the provider **once per image version**: the bytes outlive redeploys. It is still the
//! *lazy* cache — an object is written only after a live view missed it (or found it stale)
//! and the provider answered 2xx — never a bulk mirror (the fingerprint build's
//! [`ImageCache::fetch_bytes`] never writes here).
//!
//! **Versions:** a PUT for a versioned source URL records the version as
//! `x-amz-meta-source-version` metadata (signed like `Content-Type`); a GET reports it back
//! — or, for an object written before versions were recorded, its `Last-Modified` — as an
//! [`ObjectVersion`] for the staleness rule in [`super::freshness`]. Overwriting in place
//! keeps the key layout unchanged and leaves no orphaned objects.
//!
//! The store is an optimisation, never a point of failure: every outcome other than a
//! clean `200` with a non-empty body is a miss (the caller then fetches from the
//! provider), and a failed upload is logged and ignored — the freshly downloaded bytes are
//! still served. Those warnings are throttled ([`WARN_INTERVAL`]) so a bad key can't log a
//! line per image view. Uploads run in a background task, so a slow store never holds a
//! response. A transport-level failure (connect error, reset, timeout — not an HTTP status,
//! which answers fast) puts the bucket on a [`TRANSPORT_COOLDOWN`] during which it is
//! skipped outright (reads miss, writes are dropped), so a hung or unreachable store costs
//! at most one request timeout per window instead of one per image miss.
//!
//! Requests are SigV4-presigned by `rusty-s3` (sans-IO) and sent on the cache's existing
//! `image_http` client. A presigned URL carries the access key id and a signature in its
//! query string, so this module never logs a URL — only the bucket name and object key —
//! and strips the URL from any `reqwest` error before printing it.
//!
//! [`ImageCache::fetch_bytes`]: super::ImageCache::fetch_bytes

use std::fmt::Display;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use reqwest::{Client, StatusCode, header};
use rusty_s3::{Bucket, Credentials, S3Action, UrlStyle};

use super::freshness::{self, ObjectVersion};
use crate::config::ImageBucketConfig;

/// The object metadata header carrying the image version (epoch seconds) a copy was fetched
/// for — see the module docs.
const SOURCE_VERSION_HEADER: &str = "x-amz-meta-source-version";

/// Lifetime of each presigned URL. It is used immediately, so this only needs to absorb
/// a little clock skew between us and the storage provider.
const PRESIGN_TTL: Duration = Duration::from_secs(300);

/// Per-request bound on a bucket GET/PUT (connect through body). Set on these requests
/// only — the shared `image_http` client deliberately has no overall timeout — because a
/// hung bucket must degrade to "miss, fetch from the provider" quickly instead of holding
/// the image request for the client's 30s read timeout. Card images are small (tens to a
/// few hundred KB), so 10s is generous for a healthy store.
const BUCKET_REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// At most one bucket-failure warning per this window; the rest are counted and the count
/// is reported on the next line that does log (see the negative-cache rationale in
/// `docs/tradeoffs.md`, issue #214, on per-view log spam).
const WARN_INTERVAL: Duration = Duration::from_secs(60);

/// How long the bucket is skipped after a transport-level failure (see the module docs).
const TRANSPORT_COOLDOWN: Duration = Duration::from_secs(30);

/// An S3-compatible bucket the image cache reads and writes objects in.
pub struct ImageBucket {
    bucket: Bucket,
    credentials: Credentials,
    warnings: WarnThrottle,
    /// Until when the bucket is skipped after a transport failure (monotonic clock).
    cooling_until: Mutex<Option<Instant>>,
    cooldown: Duration,
}

/// Why a bucket request failed: an HTTP answer (fast — just log it) or a transport-level
/// error (connect / reset / timeout — log it **and** start the cooldown).
enum Failure {
    Status(String),
    Transport(String),
}

impl Failure {
    fn transport(err: reqwest::Error) -> Self {
        Self::Transport(err.without_url().to_string())
    }
}

/// An object read back from the bucket: its bytes and what it says about its version.
pub(super) struct StoredObject {
    pub(super) bytes: Vec<u8>,
    pub(super) version: ObjectVersion,
}

/// What a bucket GET found.
enum Lookup {
    Hit(StoredObject),
    /// The object isn't there (`404`) — the normal first-view miss, not logged.
    Miss,
    /// Anything else (bad credentials, `5xx`, network, timeout, an empty object): also
    /// treated as a miss, but worth a (throttled) warning.
    Failed(Failure),
}

impl ImageBucket {
    /// Build the bucket client from validated config. `Err` only for an endpoint/name the
    /// S3 URL builder can't use (boot-time; [`crate::config`] already rejects the common
    /// cases).
    pub fn new(config: &ImageBucketConfig) -> Result<Self, String> {
        let style = if config.path_style {
            UrlStyle::Path
        } else {
            UrlStyle::VirtualHost
        };
        let bucket = Bucket::new(
            config.endpoint.clone(),
            style,
            config.name.clone(),
            config.region.clone(),
        )
        .map_err(|err| format!("image bucket '{}': {err}", config.name))?;
        Ok(Self {
            bucket,
            credentials: Credentials::new(
                config.access_key_id.clone(),
                config.secret_access_key.clone(),
            ),
            warnings: WarnThrottle::new(WARN_INTERVAL),
            cooling_until: Mutex::new(None),
            cooldown: TRANSPORT_COOLDOWN,
        })
    }

    /// Test seam: a shorter transport cooldown.
    #[cfg(test)]
    pub(super) fn with_cooldown(mut self, cooldown: Duration) -> Self {
        self.cooldown = cooldown;
        self
    }

    /// Whether the bucket is currently being skipped after a transport failure.
    fn cooling(&self) -> bool {
        let until = self.cooling_until.lock().unwrap_or_else(|e| e.into_inner());
        until.is_some_and(|at| Instant::now() < at)
    }

    /// Record a failure: start the cooldown for a transport error, then warn (throttled).
    fn fail(&self, op: &'static str, key: &str, failure: Failure) {
        match failure {
            Failure::Status(error) => self.warn(op, key, &error, false),
            Failure::Transport(error) => {
                *self.cooling_until.lock().unwrap_or_else(|e| e.into_inner()) =
                    Some(Instant::now() + self.cooldown);
                self.warn(op, key, &error, true);
            }
        }
    }

    /// The object stored under `key` (bytes + [`ObjectVersion`]), or `None` on any kind of
    /// miss (a failure is logged, throttled). An empty object is never served: it's treated
    /// as a miss so the caller re-fetches and overwrites it.
    pub(super) async fn get(&self, client: &Client, key: &str) -> Option<StoredObject> {
        if self.cooling() {
            return None;
        }
        match self.lookup(client, key).await {
            Lookup::Hit(object) => Some(object),
            Lookup::Miss => None,
            Lookup::Failed(failure) => {
                self.fail("read", key, failure);
                None
            }
        }
    }

    async fn lookup(&self, client: &Client, key: &str) -> Lookup {
        let url = self
            .bucket
            .get_object(Some(&self.credentials), key)
            .sign(PRESIGN_TTL);
        let response = match client.get(url).timeout(BUCKET_REQUEST_TIMEOUT).send().await {
            Ok(response) => response,
            Err(err) => return Lookup::Failed(Failure::transport(err)),
        };
        let status = response.status();
        if status == StatusCode::NOT_FOUND {
            return Lookup::Miss;
        }
        if !status.is_success() {
            return Lookup::Failed(Failure::Status(format!("HTTP {status}")));
        }
        let version = object_version(response.headers());
        match response.bytes().await {
            Ok(bytes) if bytes.is_empty() => {
                Lookup::Failed(Failure::Status("empty object".to_string()))
            }
            Ok(bytes) => Lookup::Hit(StoredObject {
                bytes: bytes.to_vec(),
                version,
            }),
            Err(err) => Lookup::Failed(Failure::transport(err)),
        }
    }

    /// Store `bytes` under `key` with `content_type` (so the object is directly servable)
    /// and, for a `Some(version)`, the [`SOURCE_VERSION_HEADER`] metadata (overwriting any
    /// older copy in place). Never called with an empty body or for anything but a
    /// successful provider download. A failure is logged (throttled) and otherwise ignored:
    /// the caller serves its bytes either way. No ACL is sent, so the object inherits the
    /// bucket's (private) policy. Skipped (a no-op) while the bucket is cooling down after a
    /// transport failure.
    pub(super) async fn put(
        &self,
        client: &Client,
        key: &str,
        content_type: &str,
        bytes: &[u8],
        version: Option<u64>,
    ) {
        if self.cooling() {
            return;
        }
        if let Err(failure) = self.store(client, key, content_type, bytes, version).await {
            self.fail("write", key, failure);
        }
    }

    async fn store(
        &self,
        client: &Client,
        key: &str,
        content_type: &str,
        bytes: &[u8],
        version: Option<u64>,
    ) -> Result<(), Failure> {
        let version = version.map(|v| v.to_string());
        let mut action = self.bucket.put_object(Some(&self.credentials), key);
        // Signed, so each must be sent with exactly this value (it is, below).
        action.headers_mut().insert("content-type", content_type);
        if let Some(version) = &version {
            action
                .headers_mut()
                .insert(SOURCE_VERSION_HEADER, version.as_str());
        }
        let url = action.sign(PRESIGN_TTL);
        let mut request = client.put(url).header(header::CONTENT_TYPE, content_type);
        if let Some(version) = &version {
            request = request.header(SOURCE_VERSION_HEADER, version.as_str());
        }
        let response = request
            .timeout(BUCKET_REQUEST_TIMEOUT)
            .body(bytes.to_vec())
            .send()
            .await
            .map_err(Failure::transport)?;
        let status = response.status();
        if status.is_success() {
            Ok(())
        } else {
            Err(Failure::Status(format!("HTTP {status}")))
        }
    }

    /// Log a bucket failure at warn, at most once per [`WARN_INTERVAL`]. Names only the
    /// bucket and object key — never a (presigned) URL or a credential.
    fn warn(&self, op: &'static str, key: &str, error: &dyn Display, cooling: bool) {
        if let Some(suppressed) = self.warnings.admit() {
            let cooldown_secs = if cooling { self.cooldown.as_secs() } else { 0 };
            tracing::warn!(
                bucket = %self.bucket.name(),
                op,
                key = %key,
                error = %error,
                suppressed,
                cooldown_secs,
                "image bucket {op} failed; falling back to the provider (a transport \
                 failure skips the bucket for cooldown_secs; further bucket failures are \
                 summarised at most once a minute)"
            );
        }
    }
}

/// What an object's response headers say about its version: the
/// [`SOURCE_VERSION_HEADER`] metadata if present and valid (exact), else its
/// `Last-Modified` as epoch seconds (an unmarked object), else nothing.
fn object_version(headers: &header::HeaderMap) -> ObjectVersion {
    let text = |name| headers.get(name).and_then(|v| v.to_str().ok());
    match text(SOURCE_VERSION_HEADER).and_then(freshness::parse_epoch) {
        Some(version) => ObjectVersion::Marked(version),
        None => ObjectVersion::Unmarked(
            text(header::LAST_MODIFIED.as_str()).and_then(freshness::parse_http_date),
        ),
    }
}

/// A tiny "at most one log line per interval" gate. [`admit`](Self::admit) answers
/// `Some(suppressed)` — how many calls were swallowed since the last admitted one — when a
/// line may be logged, else counts the call and answers `None`.
struct WarnThrottle {
    interval: Duration,
    last: Mutex<Option<Instant>>,
    suppressed: AtomicU64,
}

impl WarnThrottle {
    fn new(interval: Duration) -> Self {
        Self {
            interval,
            last: Mutex::new(None),
            suppressed: AtomicU64::new(0),
        }
    }

    fn admit(&self) -> Option<u64> {
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|at| at.elapsed() < self.interval) {
            self.suppressed.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        *last = Some(Instant::now());
        Some(self.suppressed.swap(0, Ordering::Relaxed))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use reqwest::header::{HeaderMap, HeaderValue, LAST_MODIFIED};

    use super::{ObjectVersion, SOURCE_VERSION_HEADER, WarnThrottle, object_version};

    #[test]
    fn object_version_prefers_valid_metadata_then_last_modified() {
        let headers = |pairs: &[(&'static str, &'static str)]| {
            let mut map = HeaderMap::new();
            for (name, value) in pairs {
                map.insert(*name, HeaderValue::from_static(value));
            }
            map
        };
        let date = "Tue, 14 Nov 2023 22:13:20 GMT";
        assert_eq!(
            object_version(&headers(&[
                (SOURCE_VERSION_HEADER, "17"),
                ("last-modified", date)
            ])),
            ObjectVersion::Marked(17)
        );
        assert_eq!(
            object_version(&headers(&[
                (SOURCE_VERSION_HEADER, "x"),
                ("last-modified", date)
            ])),
            ObjectVersion::Unmarked(Some(1_700_000_000)),
            "invalid metadata falls back to Last-Modified"
        );
        assert_eq!(
            object_version(&headers(&[(LAST_MODIFIED.as_str(), "garbage")])),
            ObjectVersion::Unmarked(None)
        );
        assert_eq!(
            object_version(&HeaderMap::new()),
            ObjectVersion::Unmarked(None)
        );
    }

    #[test]
    fn warn_throttle_admits_one_line_per_interval_and_counts_the_rest() {
        let throttle = WarnThrottle::new(Duration::from_millis(40));
        assert_eq!(throttle.admit(), Some(0), "the first failure always logs");
        assert_eq!(throttle.admit(), None);
        assert_eq!(throttle.admit(), None);
        std::thread::sleep(Duration::from_millis(80));
        assert_eq!(
            throttle.admit(),
            Some(2),
            "the next admitted line reports how many were swallowed"
        );
        assert_eq!(throttle.admit(), None);
    }
}
