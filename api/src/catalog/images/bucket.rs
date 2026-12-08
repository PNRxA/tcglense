//! The optional S3-compatible object-storage store behind the lazy image cache
//! (`IMAGE_BUCKET_*`, see [`crate::config::ImageBucketConfig`]).
//!
//! When configured, the bucket replaces the on-disk directory as the cache's store, so a
//! deployment on ephemeral disk (DigitalOcean App Platform) still fetches each asset from
//! the provider **once, ever**: the bytes outlive redeploys. It is still the *lazy* cache —
//! an object is written only after a live view missed it and the provider answered 2xx —
//! never a bulk mirror (the fingerprint build's [`ImageCache::fetch_bytes`] never writes
//! here).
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

use crate::config::ImageBucketConfig;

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

/// What a bucket GET found.
enum Lookup {
    Hit(Vec<u8>),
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

    /// The bytes stored under `key`, or `None` on any kind of miss (a failure is logged,
    /// throttled). An empty object is never served: it's treated as a miss so the caller
    /// re-fetches and overwrites it.
    pub(super) async fn get(&self, client: &Client, key: &str) -> Option<Vec<u8>> {
        if self.cooling() {
            return None;
        }
        match self.lookup(client, key).await {
            Lookup::Hit(bytes) => Some(bytes),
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
        match response.bytes().await {
            Ok(bytes) if bytes.is_empty() => {
                Lookup::Failed(Failure::Status("empty object".to_string()))
            }
            Ok(bytes) => Lookup::Hit(bytes.to_vec()),
            Err(err) => Lookup::Failed(Failure::transport(err)),
        }
    }

    /// Store `bytes` under `key` with `content_type` (so the object is directly servable).
    /// Never called with an empty body or for anything but a successful provider download.
    /// A failure is logged (throttled) and otherwise ignored: the caller serves its bytes
    /// either way. No ACL is sent, so the object inherits the bucket's (private) policy.
    /// Skipped (a no-op) while the bucket is cooling down after a transport failure.
    pub(super) async fn put(&self, client: &Client, key: &str, content_type: &str, bytes: &[u8]) {
        if self.cooling() {
            return;
        }
        if let Err(failure) = self.store(client, key, content_type, bytes).await {
            self.fail("write", key, failure);
        }
    }

    async fn store(
        &self,
        client: &Client,
        key: &str,
        content_type: &str,
        bytes: &[u8],
    ) -> Result<(), Failure> {
        let mut action = self.bucket.put_object(Some(&self.credentials), key);
        // Signed, so it must be sent with exactly this value (it is, below).
        action.headers_mut().insert("content-type", content_type);
        let url = action.sign(PRESIGN_TTL);
        let response = client
            .put(url)
            .header(header::CONTENT_TYPE, content_type)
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

    use super::WarnThrottle;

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
