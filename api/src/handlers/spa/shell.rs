//! Where the SPA shell (the built `index.html`) comes from, cached in memory.
//!
//! Two sources, one per deployment shape:
//!
//! * **`WEB_ROOT`** (the combined image): read from `<WEB_ROOT>/index.html` on disk.
//! * **`WEB_SHELL_URL`** (split deploys, where Caddy serves the bundle and the API has no copy
//!   of it): fetched over HTTP from the web server (e.g. `http://web/index.html`).
//!
//! Either way the parsed template is kept for [`SHELL_TTL`] and then revalidated — the file's
//! mtime, or a conditional GET (`If-None-Match` / `If-Modified-Since`) — so a redeployed
//! bundle (whose asset hashes changed) is picked up within seconds, and a check that changes
//! nothing costs a `stat` or a bodyless `304`. A failed refresh keeps serving the last good
//! copy (stale beats none); with no copy at all the caller answers `503` and the edge serves its
//! own `index.html`. The fetch is single-flight and stale-while-revalidate (while one request
//! revalidates, the others get the cached copy at once; only a cold cache makes them wait),
//! bounded by [`FETCH_TIMEOUT`] (a per-request
//! timeout on the shared client — the client itself has none, by design) and capped at
//! [`MAX_SHELL_BYTES`], and never runs while a DB connection is held.

use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant, SystemTime};

use reqwest::header::{ETAG, IF_MODIFIED_SINCE, IF_NONE_MATCH, LAST_MODIFIED};

use super::template::ShellTemplate;

/// How long a loaded shell is used before it is revalidated.
pub(crate) const SHELL_TTL: Duration = Duration::from_secs(5);
/// After a failed load with nothing cached, how long before the next attempt (so a down web
/// server isn't hammered once per request).
const RETRY_AFTER_FAILURE: Duration = Duration::from_secs(2);
/// Per-request bound on the remote fetch (connect + headers + body).
pub(crate) const FETCH_TIMEOUT: Duration = Duration::from_secs(3);
/// The largest shell accepted. The real one is ~4 KB; this only stops a misconfigured URL
/// from streaming something huge into memory.
pub(crate) const MAX_SHELL_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone)]
pub(crate) enum ShellOrigin {
    Disk(PathBuf),
    Remote(String),
}

#[derive(Clone)]
struct Loaded {
    template: Arc<ShellTemplate>,
    checked_at: Instant,
    /// The disk file's mtime, or the remote's validators.
    mtime: Option<SystemTime>,
    etag: Option<String>,
    last_modified: Option<String>,
}

#[derive(Default)]
struct Cache {
    loaded: Option<Loaded>,
    failed_at: Option<Instant>,
}

/// The cached shell for one origin.
pub(crate) struct ShellSource {
    origin: ShellOrigin,
    cache: RwLock<Cache>,
    refresh: tokio::sync::Mutex<()>,
}

enum Fetched {
    Fresh(Loaded),
    Unchanged,
}

impl ShellSource {
    pub(crate) fn new(origin: ShellOrigin) -> Self {
        Self {
            origin,
            cache: RwLock::new(Cache::default()),
            refresh: tokio::sync::Mutex::new(()),
        }
    }

    fn fresh(&self) -> Option<Arc<ShellTemplate>> {
        let cache = self.cache.read().unwrap_or_else(|e| e.into_inner());
        cache
            .loaded
            .as_ref()
            .filter(|l| l.checked_at.elapsed() < SHELL_TTL)
            .map(|l| l.template.clone())
    }

    /// The last loaded shell, however old.
    fn cached(&self) -> Option<Arc<ShellTemplate>> {
        let cache = self.cache.read().unwrap_or_else(|e| e.into_inner());
        cache.loaded.as_ref().map(|l| l.template.clone())
    }

    /// The current shell, revalidating it when its TTL has run out; `None` only when no copy
    /// has ever loaded and the latest attempt failed.
    ///
    /// Stale-while-revalidate: once the TTL is up, the one request that takes the refresh lock
    /// revalidates (up to [`FETCH_TIMEOUT`]) while every other request is served the cached
    /// copy at once. Only with nothing cached at all do concurrent requests wait on the load.
    pub(crate) async fn get(&self, http: &reqwest::Client) -> Option<Arc<ShellTemplate>> {
        if let Some(template) = self.fresh() {
            return Some(template);
        }
        let _single_flight = match self.refresh.try_lock() {
            Ok(guard) => guard,
            Err(_) => match self.cached() {
                // A refresh is in flight and a good copy exists: don't wait for it.
                Some(stale) => return Some(stale),
                None => self.refresh.lock().await,
            },
        };
        if let Some(template) = self.fresh() {
            return Some(template);
        }
        let (previous, failed_at) = {
            let cache = self.cache.read().unwrap_or_else(|e| e.into_inner());
            (cache.loaded.clone(), cache.failed_at)
        };
        if previous.is_none() && failed_at.is_some_and(|at| at.elapsed() < RETRY_AFTER_FAILURE) {
            return None;
        }

        let result = self.load(previous.as_ref(), http).await;
        let mut cache = self.cache.write().unwrap_or_else(|e| e.into_inner());
        match result {
            Ok(Fetched::Fresh(loaded)) => {
                let template = loaded.template.clone();
                cache.loaded = Some(loaded);
                cache.failed_at = None;
                Some(template)
            }
            Ok(Fetched::Unchanged) | Err(_) => {
                if let Err(e) = &result {
                    tracing::warn!(origin = ?self.origin, error = %e, "could not load the SPA shell");
                }
                match cache.loaded.as_mut() {
                    // Unchanged, or a failed check with a good copy in hand: keep serving it
                    // and look again after another TTL.
                    Some(loaded) => {
                        loaded.checked_at = Instant::now();
                        Some(loaded.template.clone())
                    }
                    None => {
                        cache.failed_at = Some(Instant::now());
                        None
                    }
                }
            }
        }
    }

    async fn load(
        &self,
        previous: Option<&Loaded>,
        http: &reqwest::Client,
    ) -> Result<Fetched, String> {
        match &self.origin {
            ShellOrigin::Disk(path) => {
                let meta = tokio::fs::metadata(path)
                    .await
                    .map_err(|e| format!("stat {}: {e}", path.display()))?;
                let mtime = meta.modified().ok();
                if let Some(prev) = previous
                    && prev.mtime.is_some()
                    && prev.mtime == mtime
                {
                    return Ok(Fetched::Unchanged);
                }
                if meta.len() > MAX_SHELL_BYTES as u64 {
                    return Err(format!(
                        "{} is larger than {MAX_SHELL_BYTES} bytes",
                        path.display()
                    ));
                }
                let raw = tokio::fs::read_to_string(path)
                    .await
                    .map_err(|e| format!("read {}: {e}", path.display()))?;
                Ok(Fetched::Fresh(Loaded {
                    template: Arc::new(ShellTemplate::parse(raw)),
                    checked_at: Instant::now(),
                    mtime,
                    etag: None,
                    last_modified: None,
                }))
            }
            ShellOrigin::Remote(url) => {
                let mut request = http.get(url).timeout(FETCH_TIMEOUT);
                if let Some(prev) = previous {
                    if let Some(etag) = &prev.etag {
                        request = request.header(IF_NONE_MATCH, etag);
                    }
                    if let Some(lm) = &prev.last_modified {
                        request = request.header(IF_MODIFIED_SINCE, lm);
                    }
                }
                let mut response = request
                    .send()
                    .await
                    .map_err(|e| format!("GET {url}: {e}"))?;
                let status = response.status();
                if status == reqwest::StatusCode::NOT_MODIFIED && previous.is_some() {
                    return Ok(Fetched::Unchanged);
                }
                if !status.is_success() {
                    return Err(format!("GET {url}: HTTP {status}"));
                }
                if response
                    .content_length()
                    .is_some_and(|len| len > MAX_SHELL_BYTES as u64)
                {
                    return Err(format!(
                        "GET {url}: body larger than {MAX_SHELL_BYTES} bytes"
                    ));
                }
                let header = |name| {
                    response
                        .headers()
                        .get(name)
                        .and_then(|v: &reqwest::header::HeaderValue| v.to_str().ok())
                        .map(str::to_string)
                };
                let etag = header(ETAG);
                let last_modified = header(LAST_MODIFIED);
                let mut body: Vec<u8> = Vec::new();
                while let Some(chunk) = response
                    .chunk()
                    .await
                    .map_err(|e| format!("GET {url}: {e}"))?
                {
                    if body.len() + chunk.len() > MAX_SHELL_BYTES {
                        return Err(format!(
                            "GET {url}: body larger than {MAX_SHELL_BYTES} bytes"
                        ));
                    }
                    body.extend_from_slice(&chunk);
                }
                let raw = String::from_utf8(body).map_err(|_| format!("GET {url}: not UTF-8"))?;
                Ok(Fetched::Fresh(Loaded {
                    template: Arc::new(ShellTemplate::parse(raw)),
                    checked_at: Instant::now(),
                    mtime: None,
                    etag,
                    last_modified,
                }))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn disk_shell_loads_caches_and_survives_removal() {
        let dir = std::env::temp_dir().join("tcglense-spa-shell-disk");
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("index.html");
        std::fs::write(
            &file,
            "<html><head><title>A</title></head><body><div id=\"app\"></div></body></html>",
        )
        .expect("write shell");
        let source = ShellSource::new(ShellOrigin::Disk(file.clone()));
        let http = reqwest::Client::new();
        let first = source.get(&http).await.expect("loads");
        assert!(first.raw().contains("<title>A</title>"));
        // Within the TTL the same parsed template is reused.
        let again = source.get(&http).await.expect("cached");
        assert!(Arc::ptr_eq(&first, &again));
        // A failed revalidation keeps serving the last good copy.
        std::fs::remove_file(&file).expect("remove shell");
        source
            .cache
            .write()
            .expect("lock")
            .loaded
            .as_mut()
            .expect("loaded")
            .checked_at = Instant::now() - SHELL_TTL;
        let stale = source.get(&http).await.expect("stale copy");
        assert!(Arc::ptr_eq(&first, &stale));
    }

    #[tokio::test]
    async fn a_stale_shell_is_served_at_once_while_another_request_revalidates() {
        let dir = std::env::temp_dir().join("tcglense-spa-shell-swr");
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("index.html");
        std::fs::write(
            &file,
            "<html><head><title>S</title></head><body></body></html>",
        )
        .expect("write shell");
        let source = ShellSource::new(ShellOrigin::Disk(file));
        let http = reqwest::Client::new();
        let first = source.get(&http).await.expect("loads");
        source
            .cache
            .write()
            .expect("lock")
            .loaded
            .as_mut()
            .expect("loaded")
            .checked_at = Instant::now() - SHELL_TTL;

        // Another request holds the refresh (a slow revalidation in flight): this one gets the
        // cached copy immediately instead of queueing behind it.
        let refreshing = source.refresh.lock().await;
        let stale = tokio::time::timeout(Duration::from_millis(200), source.get(&http))
            .await
            .expect("served without waiting on the refresh")
            .expect("the stale copy");
        assert!(Arc::ptr_eq(&first, &stale));
        drop(refreshing);
        // With the lock free, the next request revalidates (unchanged mtime → same copy).
        let again = source.get(&http).await.expect("revalidated");
        assert!(Arc::ptr_eq(&first, &again));
        assert!(source.fresh().is_some());
    }

    #[tokio::test]
    async fn with_nothing_cached_a_request_waits_for_the_load_in_flight() {
        let source = ShellSource::new(ShellOrigin::Disk(
            std::env::temp_dir().join("tcglense-spa-shell-cold/missing/index.html"),
        ));
        let http = reqwest::Client::new();
        let refreshing = source.refresh.lock().await;
        assert!(
            tokio::time::timeout(Duration::from_millis(100), source.get(&http))
                .await
                .is_err(),
            "a cold cache has nothing to serve, so the request waits for the load"
        );
        drop(refreshing);
        assert!(source.get(&http).await.is_none());
    }

    #[tokio::test]
    async fn a_missing_shell_with_nothing_cached_is_none() {
        let source = ShellSource::new(ShellOrigin::Disk(
            std::env::temp_dir().join("tcglense-spa-shell-none/missing/index.html"),
        ));
        assert!(source.get(&reqwest::Client::new()).await.is_none());
        // And it doesn't retry on every call.
        assert!(source.cache.read().expect("lock").failed_at.is_some());
    }

    #[tokio::test]
    async fn an_unreachable_remote_shell_is_none() {
        // Port 9 (discard) on loopback: refused immediately, no network needed.
        let source = ShellSource::new(ShellOrigin::Remote("http://127.0.0.1:9/index.html".into()));
        assert!(source.get(&reqwest::Client::new()).await.is_none());
    }
}
