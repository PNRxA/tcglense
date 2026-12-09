//! The object-storage store end to end: an [`ImageCache`] with a bucket, against an
//! in-process fake S3 (path-style, in-memory, counting, told to fail on demand) and the
//! counting upstream from the sibling `tests` module. The fake is shared with
//! `freshness_tests` (image-version refresh).

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU16, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use axum::body::Bytes;
use axum::extract::{Path, RawQuery, State};
use axum::http::{HeaderMap, StatusCode as AxumStatus};
use axum::routing::get;
use reqwest::{Client, StatusCode};
use url::Url;

use std::time::Duration;

use super::tests::{
    no_redirect_client, spawn_counting_server, spawn_redirect_server, unique_tmp_dir,
};
use super::{ImageBucket, ImageCache, ImageError};
use crate::config::ImageBucketConfig;

const BUCKET: &str = "test-bucket";
/// A deliberately fake, obviously-not-a-credential secret, so the test can assert it never
/// travels on the wire.
const SECRET: &str = "fake-secret-for-tests-only";

/// How long [`FakeS3::assert_puts_settled`] waits for a stray background PUT. A loopback PUT
/// lands in about a millisecond; this only bounds the wait when none comes.
const PUT_SETTLE: Duration = Duration::from_millis(150);

/// The object metadata header the store records an image version in.
pub(super) const VERSION_HEADER: &str = "x-amz-meta-source-version";

/// One request the fake received: method, the object key, the raw query, every header.
pub(super) struct Seen {
    pub(super) method: &'static str,
    key: String,
    pub(super) query: String,
    pub(super) headers: Vec<(String, String)>,
}

impl Seen {
    pub(super) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
}

/// One stored object: bytes, `Content-Type`, the `x-amz-meta-source-version` metadata (if
/// it was written with one) and the `Last-Modified` the fake answers with (if any).
#[derive(Clone)]
struct StoredObject {
    bytes: Vec<u8>,
    content_type: String,
    version: Option<String>,
    last_modified: Option<String>,
}

/// In-memory S3 stand-in. `fail_get` / `fail_put` = a status to answer instead (0 = behave).
#[derive(Default)]
pub(super) struct FakeS3 {
    objects: Mutex<HashMap<String, StoredObject>>,
    pub(super) gets: AtomicU64,
    pub(super) puts: AtomicU64,
    /// PUTs the fake has finished handling — uploads run in a background task, so tests
    /// wait on this ([`FakeS3::wait_for_puts`]) rather than sleeping.
    puts_done: AtomicU64,
    put_done: tokio::sync::Notify,
    fail_get: AtomicU16,
    pub(super) fail_put: AtomicU16,
    pub(super) seen: Mutex<Vec<Seen>>,
}

impl FakeS3 {
    fn record(&self, method: &'static str, key: &str, query: Option<String>, headers: &HeaderMap) {
        let headers = headers
            .iter()
            .map(|(k, v)| {
                (
                    k.to_string(),
                    String::from_utf8_lossy(v.as_bytes()).into_owned(),
                )
            })
            .collect();
        self.seen.lock().expect("seen lock").push(Seen {
            method,
            key: key.to_string(),
            query: query.unwrap_or_default(),
            headers,
        });
    }

    /// Wait (bounded) until `n` PUTs have been handled.
    pub(super) async fn wait_for_puts(&self, n: u64) {
        let wait = async {
            loop {
                let notified = self.put_done.notified();
                if self.puts_done.load(Ordering::SeqCst) >= n {
                    return;
                }
                notified.await;
            }
        };
        tokio::time::timeout(Duration::from_secs(5), wait)
            .await
            .expect("the background bucket PUT did not complete in time");
    }

    /// Assert that exactly `expected` PUTs were sent, after giving any stray background PUT
    /// a real chance to land: uploads are spawned tasks, and on a current-thread test
    /// runtime one has not run yet when the `get` that spawned it returns. Waits (bounded,
    /// [`PUT_SETTLE`]) for a PUT beyond `expected` to be handled, then checks the count.
    pub(super) async fn assert_puts_settled(&self, expected: u64) {
        let stray = async {
            loop {
                let notified = self.put_done.notified();
                if self.puts_done.load(Ordering::SeqCst) > expected {
                    return;
                }
                notified.await;
            }
        };
        let _ = tokio::time::timeout(PUT_SETTLE, stray).await;
        assert_eq!(self.puts.load(Ordering::SeqCst), expected, "PUTs sent");
    }

    pub(super) fn object(&self, key: &str) -> Option<(Vec<u8>, String)> {
        self.stored(key).map(|o| (o.bytes, o.content_type))
    }

    /// The `x-amz-meta-source-version` the object under `key` was written with, if any.
    pub(super) fn object_version(&self, key: &str) -> Option<String> {
        self.stored(key).and_then(|o| o.version)
    }

    fn stored(&self, key: &str) -> Option<StoredObject> {
        self.objects.lock().expect("objects lock").get(key).cloned()
    }

    pub(super) fn insert(&self, key: &str, bytes: &[u8], content_type: &str) {
        self.insert_with(key, bytes, content_type, None, None);
    }

    /// Seed an object with optional version metadata and an optional `Last-Modified`
    /// (epoch seconds, answered as an HTTP date).
    pub(super) fn insert_with(
        &self,
        key: &str,
        bytes: &[u8],
        content_type: &str,
        version: Option<u64>,
        last_modified: Option<u64>,
    ) {
        let last_modified = last_modified.map(|secs| {
            let at = chrono::DateTime::from_timestamp(secs as i64, 0).expect("valid epoch");
            http_date(at)
        });
        self.put_object(
            key,
            StoredObject {
                bytes: bytes.to_vec(),
                content_type: content_type.to_string(),
                version: version.map(|v| v.to_string()),
                last_modified,
            },
        );
    }

    fn put_object(&self, key: &str, object: StoredObject) {
        self.objects
            .lock()
            .expect("objects lock")
            .insert(key.to_string(), object);
    }
}

/// An RFC 7231 IMF-fixdate (`Sun, 06 Nov 1994 08:49:37 GMT`), as S3 sends `Last-Modified`.
fn http_date(at: chrono::DateTime<chrono::Utc>) -> String {
    at.format("%a, %d %b %Y %H:%M:%S GMT").to_string()
}

async fn fake_get(
    State(s3): State<Arc<FakeS3>>,
    Path((bucket, key)): Path<(String, String)>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> (AxumStatus, HeaderMap, Vec<u8>) {
    s3.gets.fetch_add(1, Ordering::SeqCst);
    s3.record("GET", &key, query, &headers);
    let mut out = HeaderMap::new();
    let fail = s3.fail_get.load(Ordering::SeqCst);
    if fail != 0 {
        return (AxumStatus::from_u16(fail).expect("status"), out, Vec::new());
    }
    match (bucket == BUCKET).then(|| s3.stored(&key)).flatten() {
        Some(object) => {
            if let Some(version) = object.version {
                out.insert(VERSION_HEADER, version.parse().expect("header value"));
            }
            if let Some(at) = object.last_modified {
                out.insert("last-modified", at.parse().expect("header value"));
            }
            (AxumStatus::OK, out, object.bytes)
        }
        None => (
            AxumStatus::NOT_FOUND,
            out,
            b"<Error><Code>NoSuchKey</Code></Error>".to_vec(),
        ),
    }
}

async fn fake_put(
    State(s3): State<Arc<FakeS3>>,
    path: Path<(String, String)>,
    query: RawQuery,
    headers: HeaderMap,
    body: Bytes,
) -> AxumStatus {
    let status = handle_put(&s3, path, query, headers, body);
    s3.puts_done.fetch_add(1, Ordering::SeqCst);
    s3.put_done.notify_waiters();
    status
}

fn handle_put(
    s3: &FakeS3,
    Path((bucket, key)): Path<(String, String)>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
    body: Bytes,
) -> AxumStatus {
    s3.puts.fetch_add(1, Ordering::SeqCst);
    s3.record("PUT", &key, query, &headers);
    let fail = s3.fail_put.load(Ordering::SeqCst);
    if fail != 0 {
        return AxumStatus::from_u16(fail).expect("status");
    }
    if bucket != BUCKET {
        return AxumStatus::NOT_FOUND;
    }
    let text = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
    };
    // Like S3: the object keeps the PUT's metadata, stamped with the time it was written.
    s3.put_object(
        &key,
        StoredObject {
            bytes: body.to_vec(),
            content_type: text("content-type").unwrap_or_default(),
            version: text(VERSION_HEADER),
            last_modified: Some(http_date(chrono::Utc::now())),
        },
    );
    AxumStatus::OK
}

pub(super) async fn spawn_fake_s3() -> (SocketAddr, Arc<FakeS3>) {
    let s3 = Arc::new(FakeS3::default());
    let app = axum::Router::new()
        .route("/{bucket}/{*key}", get(fake_get).put(fake_put))
        .with_state(s3.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind fake s3");
    let addr = listener.local_addr().expect("fake s3 addr");
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (addr, s3)
}

pub(super) fn bucket_at(addr: SocketAddr) -> ImageBucket {
    ImageBucket::new(&ImageBucketConfig {
        endpoint: Url::parse(&format!("http://{addr}")).expect("endpoint"),
        name: BUCKET.to_string(),
        region: "us-east-1".to_string(),
        access_key_id: "FAKEKEYID".to_string(),
        secret_access_key: SECRET.to_string(),
        path_style: true,
    })
    .expect("bucket client")
}

pub(super) fn cache_with_bucket(
    dir: &std::path::Path,
    addr: SocketAddr,
    cdn_mode: bool,
) -> ImageCache {
    ImageCache::new(dir.to_path_buf(), Client::new(), cdn_mode).with_bucket(Some(bucket_at(addr)))
}

#[tokio::test]
async fn miss_fetches_once_stores_and_a_redeploy_serves_from_the_bucket() {
    let (upstream, hits) = spawn_counting_server(500, 0, b"CARD-ART".to_vec()).await;
    let (s3_addr, s3) = spawn_fake_s3().await;
    let dir = unique_tmp_dir("bucket-roundtrip");
    let url = format!("http://{upstream}/art.jpg");

    let cache = cache_with_bucket(&dir, s3_addr, true);
    let first = cache
        .get("mtg", "normal", "ABC", &url)
        .await
        .expect("first view");
    assert_eq!(first.bytes, b"CARD-ART");
    assert_eq!(first.content_type, "image/jpeg");
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    s3.wait_for_puts(1).await;
    assert_eq!(s3.puts.load(Ordering::SeqCst), 1);
    let (stored, content_type) = s3
        .object("mtg/normal/abc.jpg")
        .expect("stored under the sanitised disk-layout key");
    assert_eq!(stored, b"CARD-ART");
    assert_eq!(content_type, "image/jpeg");

    // A fresh cache (a redeploy: empty memory, empty disk) is served by the bucket, even
    // with the provider unreachable.
    let redeployed = cache_with_bucket(&dir, s3_addr, true);
    let served = redeployed
        .get("mtg", "normal", "ABC", "http://127.0.0.1:1/gone")
        .await
        .expect("served from the bucket");
    assert_eq!(served.bytes, b"CARD-ART");
    assert_eq!(served.content_type, "image/jpeg");
    assert_eq!(hits.load(Ordering::SeqCst), 1, "no second provider fetch");
    s3.assert_puts_settled(1).await; // a hit writes nothing

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn bucket_mode_never_touches_base_dir_with_or_without_cdn_mode() {
    for cdn_mode in [false, true] {
        let (upstream, _) = spawn_counting_server(500, 0, b"PNG".to_vec()).await;
        let (s3_addr, _) = spawn_fake_s3().await;
        let dir = unique_tmp_dir("bucket-nodisk");
        let cache = cache_with_bucket(&dir, s3_addr, cdn_mode);
        let url = format!("http://{upstream}/a.png");

        cache.get("mtg", "png", "x", &url).await.expect("miss");
        cache.get("mtg", "png", "x", &url).await.expect("hit");
        assert!(
            !dir.exists(),
            "bucket mode (cdn_mode={cdn_mode}) must not create the image dir"
        );
    }
}

#[tokio::test]
async fn bucket_read_failures_fall_back_to_the_provider() {
    for status in [500, 503, 403] {
        let (upstream, hits) = spawn_counting_server(500, 0, b"FALLBACK".to_vec()).await;
        let (s3_addr, s3) = spawn_fake_s3().await;
        s3.insert("mtg/normal/k.jpg", b"STALE", "image/jpeg");
        s3.fail_get.store(status, Ordering::SeqCst);
        let dir = unique_tmp_dir("bucket-getfail");
        let cache = cache_with_bucket(&dir, s3_addr, true);

        let image = cache
            .get("mtg", "normal", "k", &format!("http://{upstream}/k.jpg"))
            .await
            .expect("a failing bucket read must not fail the image");
        assert_eq!(image.bytes, b"FALLBACK", "bucket HTTP {status} = miss");
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }
}

#[tokio::test]
async fn an_unreachable_bucket_falls_back_to_the_provider() {
    let (upstream, hits) = spawn_counting_server(500, 0, b"UP".to_vec()).await;
    let dir = unique_tmp_dir("bucket-down");
    let dead: SocketAddr = "127.0.0.1:1".parse().expect("addr");
    let cache = cache_with_bucket(&dir, dead, true);

    let image = cache
        .get("mtg", "normal", "k", &format!("http://{upstream}/k.jpg"))
        .await
        .expect("a dead bucket must not fail the image");
    assert_eq!(image.bytes, b"UP");
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert!(!dir.exists());
}

#[tokio::test]
async fn a_failed_upload_still_serves_the_download() {
    let (upstream, hits) = spawn_counting_server(500, 0, b"FRESH".to_vec()).await;
    let (s3_addr, s3) = spawn_fake_s3().await;
    s3.fail_put.store(500, Ordering::SeqCst);
    let dir = unique_tmp_dir("bucket-putfail");
    let cache = cache_with_bucket(&dir, s3_addr, true);

    let image = cache
        .get("mtg", "normal", "k", &format!("http://{upstream}/k.jpg"))
        .await
        .expect("a failed PUT must not fail the image");
    assert_eq!(image.bytes, b"FRESH");
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    s3.wait_for_puts(1).await;
    assert_eq!(s3.puts.load(Ordering::SeqCst), 1);
    assert!(s3.object("mtg/normal/k.jpg").is_none());
}

#[tokio::test]
async fn upstream_unavailable_is_negatively_cached_and_never_stored() {
    let (upstream, hits) = spawn_counting_server(403, u64::MAX, Vec::new()).await;
    let (s3_addr, s3) = spawn_fake_s3().await;
    let dir = unique_tmp_dir("bucket-neg");
    let cache = cache_with_bucket(&dir, s3_addr, true);
    let url = format!("http://{upstream}/none.jpg");

    for _ in 0..2 {
        let out = cache.get("products", "normal", "404id", &url).await;
        assert!(matches!(out, Err(ImageError::Unavailable(s)) if s == StatusCode::FORBIDDEN));
    }
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "the repeat is served from memory"
    );
    assert_eq!(
        s3.gets.load(Ordering::SeqCst),
        1,
        "a negative-cache hit short-circuits before the bucket too"
    );
    s3.assert_puts_settled(0).await; // nothing is written for a 4xx
}

#[tokio::test]
async fn transient_upstream_failure_writes_nothing() {
    let (upstream, _) = spawn_counting_server(502, u64::MAX, Vec::new()).await;
    let (s3_addr, s3) = spawn_fake_s3().await;
    let dir = unique_tmp_dir("bucket-5xx");
    let cache = cache_with_bucket(&dir, s3_addr, true);

    let out = cache
        .get("mtg", "normal", "k", &format!("http://{upstream}/k.jpg"))
        .await;
    assert!(matches!(out, Err(ImageError::Http(_))));
    s3.assert_puts_settled(0).await;
}

#[tokio::test]
async fn empty_bodies_are_never_stored_or_served() {
    // An empty upstream body is passed through (as on the other stores) but not stored.
    let (upstream, _) = spawn_counting_server(500, 0, Vec::new()).await;
    let (s3_addr, s3) = spawn_fake_s3().await;
    let dir = unique_tmp_dir("bucket-empty");
    let cache = cache_with_bucket(&dir, s3_addr, true);
    let image = cache
        .get("mtg", "normal", "e", &format!("http://{upstream}/e.jpg"))
        .await
        .expect("empty upstream");
    assert!(image.bytes.is_empty());
    s3.assert_puts_settled(0).await;

    // An empty object already in the bucket is a miss: re-fetched and overwritten.
    let (upstream, hits) = spawn_counting_server(500, 0, b"REAL".to_vec()).await;
    s3.insert("mtg/normal/z.jpg", b"", "image/jpeg");
    let image = cache
        .get("mtg", "normal", "z", &format!("http://{upstream}/z.jpg"))
        .await
        .expect("empty object = miss");
    assert_eq!(image.bytes, b"REAL");
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    s3.wait_for_puts(1).await;
    assert_eq!(s3.object("mtg/normal/z.jpg").expect("rewritten").0, b"REAL");
}

#[tokio::test]
async fn svg_round_trips_with_its_content_type() {
    let (upstream, hits) = spawn_counting_server(500, 0, b"<svg/>".to_vec()).await;
    let (s3_addr, s3) = spawn_fake_s3().await;
    let dir = unique_tmp_dir("bucket-svg");
    let cache = cache_with_bucket(&dir, s3_addr, false);

    let icon = cache
        .get_svg("mtg", "sets", "DSK", &format!("http://{upstream}/dsk.svg"))
        .await
        .expect("svg miss");
    assert_eq!(icon.content_type, "image/svg+xml");
    s3.wait_for_puts(1).await;
    let (bytes, content_type) = s3.object("mtg/sets/dsk.svg").expect("svg stored");
    assert_eq!(bytes, b"<svg/>");
    assert_eq!(content_type, "image/svg+xml");

    let again = cache_with_bucket(&dir, s3_addr, false)
        .get_svg("mtg", "sets", "DSK", "http://127.0.0.1:1/gone")
        .await
        .expect("svg from the bucket");
    assert_eq!(again.bytes, b"<svg/>");
    assert_eq!(again.content_type, "image/svg+xml");
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert!(!dir.exists());
}

#[tokio::test]
async fn bucket_requests_are_sigv4_signed_and_never_carry_the_secret() {
    let (upstream, _) = spawn_counting_server(500, 0, b"SIGNED".to_vec()).await;
    let (s3_addr, s3) = spawn_fake_s3().await;
    let dir = unique_tmp_dir("bucket-sig");
    let cache = cache_with_bucket(&dir, s3_addr, true);
    cache
        .get("mtg", "large", "sig", &format!("http://{upstream}/s.jpg"))
        .await
        .expect("fetch");
    s3.wait_for_puts(1).await;

    let seen = s3.seen.lock().expect("seen lock");
    let methods: Vec<&str> = seen.iter().map(|s| s.method).collect();
    assert_eq!(methods, ["GET", "PUT"]);
    for req in seen.iter() {
        assert_eq!(req.key, "mtg/large/sig.jpg");
        assert!(
            req.query.contains("X-Amz-Algorithm=AWS4-HMAC-SHA256"),
            "{} is SigV4: {}",
            req.method,
            req.query
        );
        assert!(req.query.contains("X-Amz-Signature="));
        assert!(req.query.contains("X-Amz-Credential=FAKEKEYID%2F"));
        assert!(!req.query.contains(SECRET), "the secret never travels");
        assert!(
            req.headers.iter().all(|(_, v)| !v.contains(SECRET)),
            "the secret never travels in a header"
        );
        assert!(
            !req.query.contains("x-amz-acl") && req.headers.iter().all(|(k, _)| k != "x-amz-acl"),
            "no ACL: objects inherit the private bucket policy"
        );
    }
    let put = &seen[1];
    assert!(
        put.query
            .contains("X-Amz-SignedHeaders=content-type%3Bhost&"),
        "the PUT signs its Content-Type (and nothing else): {}",
        put.query
    );
    assert_eq!(
        put.header(VERSION_HEADER),
        None,
        "an unversioned source URL sends no version metadata"
    );
}

#[tokio::test]
async fn a_webp_source_is_stored_and_served_as_webp() {
    let (upstream, hits) = spawn_counting_server(500, 0, b"RIFF-WEBP".to_vec()).await;
    let (s3_addr, s3) = spawn_fake_s3().await;
    let dir = unique_tmp_dir("bucket-webp");
    let url = format!("http://{upstream}/display/front/a/b/abc.webp?1783922244");

    let image = cache_with_bucket(&dir, s3_addr, true)
        .get("mtg", "large", "abc", &url)
        .await
        .expect("miss");
    assert_eq!(image.content_type, "image/webp");
    s3.wait_for_puts(1).await;
    let (bytes, content_type) = s3.object("mtg/large/abc.webp").expect("webp key");
    assert_eq!(bytes, b"RIFF-WEBP");
    assert_eq!(content_type, "image/webp");

    let again = cache_with_bucket(&dir, s3_addr, true)
        .get("mtg", "large", "abc", "http://127.0.0.1:1/gone/abc.webp")
        .await
        .expect("bucket hit");
    assert_eq!(again.content_type, "image/webp");
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn an_upstream_redirect_is_unavailable_and_never_stored() {
    // Redirects are disabled on the image client, so a 3xx (with a body) is a definitive
    // "not here": never served, never uploaded, negatively cached.
    let (upstream, hits) = spawn_redirect_server().await;
    let (s3_addr, s3) = spawn_fake_s3().await;
    let dir = unique_tmp_dir("bucket-302");
    let cache = ImageCache::new(dir.clone(), no_redirect_client(), true)
        .with_bucket(Some(bucket_at(s3_addr)));
    let url = format!("http://{upstream}/moved.jpg");

    for _ in 0..2 {
        let out = cache.get("mtg", "normal", "moved", &url).await;
        assert!(matches!(out, Err(ImageError::Unavailable(s)) if s == StatusCode::FOUND));
    }
    assert_eq!(hits.load(Ordering::SeqCst), 1, "negatively cached");
    s3.assert_puts_settled(0).await; // nothing uploaded for a 3xx
}

/// A "bucket" that accepts each connection and drops it straight away — a transport-level
/// failure every time — counting the connections it saw.
async fn spawn_dropping_bucket() -> (SocketAddr, Arc<AtomicU64>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind dropping bucket");
    let addr = listener.local_addr().expect("addr");
    let accepted = Arc::new(AtomicU64::new(0));
    let counter = accepted.clone();
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            counter.fetch_add(1, Ordering::SeqCst);
            drop(socket);
        }
    });
    (addr, accepted)
}

#[tokio::test]
async fn a_transport_failure_skips_the_bucket_for_the_cooldown() {
    let (upstream, hits) = spawn_counting_server(500, 0, b"UP".to_vec()).await;
    let (bucket_addr, accepted) = spawn_dropping_bucket().await;
    let dir = unique_tmp_dir("bucket-cooldown");
    let bucket = bucket_at(bucket_addr).with_cooldown(Duration::from_millis(300));
    let cache = ImageCache::new(dir.clone(), Client::new(), true).with_bucket(Some(bucket));
    let url = |k: &str| format!("http://{upstream}/{k}.jpg");

    // First miss: the bucket GET fails at the transport level → cooldown starts; the image
    // is still served from the provider, and the background PUT is skipped.
    let first = cache
        .get("mtg", "normal", "a", &url("a"))
        .await
        .expect("served");
    assert_eq!(first.bytes, b"UP");
    let after_first = accepted.load(Ordering::SeqCst);
    assert!(after_first >= 1, "the first GET reached the bucket");

    // Within the cooldown the bucket is not contacted at all (neither GET nor PUT).
    cache
        .get("mtg", "normal", "b", &url("b"))
        .await
        .expect("served");
    tokio::task::yield_now().await;
    assert_eq!(
        accepted.load(Ordering::SeqCst),
        after_first,
        "skipped while cooling"
    );
    assert_eq!(hits.load(Ordering::SeqCst), 2);

    // After it, the bucket is tried again.
    tokio::time::sleep(Duration::from_millis(400)).await;
    cache
        .get("mtg", "normal", "c", &url("c"))
        .await
        .expect("served");
    assert!(
        accepted.load(Ordering::SeqCst) > after_first,
        "re-tried after the cooldown"
    );
    assert!(!dir.exists());
}
