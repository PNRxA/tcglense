//! Image-version refresh end to end, on both persisting stores: a stored copy strictly older
//! than the source URL's `?<epoch>` is re-fetched lazily on a live view and overwritten in
//! place; a failed refresh serves the stale copy and is negatively cached under its own key;
//! an unversioned URL and a set icon never refresh. Bucket cases run against the fake S3
//! from `bucket_tests`, disk cases against a temp directory; the upstream is the counting
//! server from the `tests` module.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::{Client, StatusCode};

use super::bucket_tests::{VERSION_HEADER, cache_with_bucket, spawn_fake_s3};
use super::freshness::LEGACY_MARGIN;
use super::tests::{spawn_counting_server, unique_tmp_dir};
use super::{ImageCache, ImageError};

/// The current image version every versioned source URL here carries.
const CUR: u64 = 1_700_000_000;
const KEY: &str = "mtg/normal/k.jpg";

/// A source URL on the test upstream with `CUR` as its version.
fn versioned(upstream: std::net::SocketAddr, file: &str) -> String {
    format!("http://{upstream}/{file}?{CUR}")
}

// ---------------------------------------------------------------- bucket

#[tokio::test]
async fn a_versioned_put_records_and_signs_the_version() {
    let (upstream, _) = spawn_counting_server(500, 0, b"ART".to_vec()).await;
    let (s3_addr, s3) = spawn_fake_s3().await;
    let cache = cache_with_bucket(&unique_tmp_dir("fr-put"), s3_addr, true);

    cache
        .get("mtg", "normal", "k", &versioned(upstream, "k.jpg"))
        .await
        .expect("miss");
    s3.wait_for_puts(1).await;

    assert_eq!(s3.object_version(KEY).as_deref(), Some("1700000000"));
    let seen = s3.seen.lock().expect("seen lock");
    let put = seen.iter().find(|r| r.method == "PUT").expect("a PUT");
    assert_eq!(put.header(VERSION_HEADER), Some("1700000000"));
    assert!(
        put.query
            .contains("X-Amz-SignedHeaders=content-type%3Bhost%3Bx-amz-meta-source-version&"),
        "the version metadata is signed: {}",
        put.query
    );
}

#[tokio::test]
async fn a_marked_object_at_or_after_the_current_version_is_served() {
    for recorded in [CUR, CUR + 5] {
        let (upstream, hits) = spawn_counting_server(500, 0, b"NEW".to_vec()).await;
        let (s3_addr, s3) = spawn_fake_s3().await;
        s3.insert_with(KEY, b"KEPT", "image/jpeg", Some(recorded), None);
        let cache = cache_with_bucket(&unique_tmp_dir("fr-marked"), s3_addr, true);

        let image = cache
            .get("mtg", "normal", "k", &versioned(upstream, "k.jpg"))
            .await
            .expect("hit");
        assert_eq!(image.bytes, b"KEPT", "recorded {recorded} vs current {CUR}");
        assert_eq!(hits.load(Ordering::SeqCst), 0);
        assert_eq!(s3.puts.load(Ordering::SeqCst), 0);
    }
}

#[tokio::test]
async fn an_older_marked_object_is_refreshed_once_and_overwritten() {
    let (upstream, hits) = spawn_counting_server(500, 0, b"HIGH-RES".to_vec()).await;
    let (s3_addr, s3) = spawn_fake_s3().await;
    s3.insert_with(KEY, b"LOW-RES", "image/jpeg", Some(CUR - 1), None);
    let cache = cache_with_bucket(&unique_tmp_dir("fr-older"), s3_addr, true);
    let url = versioned(upstream, "k.jpg");

    let image = cache
        .get("mtg", "normal", "k", &url)
        .await
        .expect("refresh");
    assert_eq!(image.bytes, b"HIGH-RES", "the new bytes are served");
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    s3.wait_for_puts(1).await;
    assert_eq!(s3.object(KEY).expect("object").0, b"HIGH-RES");
    assert_eq!(s3.object_version(KEY).as_deref(), Some("1700000000"));

    let again = cache.get("mtg", "normal", "k", &url).await.expect("hit");
    assert_eq!(again.bytes, b"HIGH-RES");
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "the next view is a plain hit"
    );
    assert_eq!(s3.puts.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn an_unmarked_object_is_fresh_only_well_after_the_version() {
    let margin = LEGACY_MARGIN.as_secs();
    // Last-Modified comfortably past `cur + margin`: fresh, no provider fetch.
    let (upstream, hits) = spawn_counting_server(500, 0, b"NEW".to_vec()).await;
    let (s3_addr, s3) = spawn_fake_s3().await;
    s3.insert_with(KEY, b"OLD", "image/jpeg", None, Some(CUR + margin + 3600));
    let cache = cache_with_bucket(&unique_tmp_dir("fr-legacy"), s3_addr, true);
    let url = versioned(upstream, "k.jpg");
    let image = cache.get("mtg", "normal", "k", &url).await.expect("hit");
    assert_eq!(image.bytes, b"OLD");
    assert_eq!(hits.load(Ordering::SeqCst), 0);

    // Stored just after the update (inside the margin) or with no Last-Modified at all:
    // refreshed once, then marked — so the next view is a plain hit (no loop).
    for last_modified in [Some(CUR + 60), None] {
        let (upstream, hits) = spawn_counting_server(500, 0, b"NEW".to_vec()).await;
        let (s3_addr, s3) = spawn_fake_s3().await;
        s3.insert_with(KEY, b"OLD", "image/jpeg", None, last_modified);
        let cache = cache_with_bucket(&unique_tmp_dir("fr-legacy"), s3_addr, true);
        let url = versioned(upstream, "k.jpg");

        let image = cache
            .get("mtg", "normal", "k", &url)
            .await
            .expect("refresh");
        assert_eq!(image.bytes, b"NEW", "Last-Modified {last_modified:?}");
        s3.wait_for_puts(1).await;
        assert_eq!(s3.object_version(KEY).as_deref(), Some("1700000000"));
        let again = cache.get("mtg", "normal", "k", &url).await.expect("hit");
        assert_eq!(again.bytes, b"NEW");
        assert_eq!(hits.load(Ordering::SeqCst), 1, "refreshed exactly once");
    }
}

#[tokio::test]
async fn a_bucket_refresh_failing_transiently_serves_the_stale_object() {
    let (upstream, hits) = spawn_counting_server(502, u64::MAX, Vec::new()).await;
    let (s3_addr, s3) = spawn_fake_s3().await;
    s3.insert_with(KEY, b"STALE", "image/jpeg", Some(CUR - 1), None);
    let cache = cache_with_bucket(&unique_tmp_dir("fr-b5xx"), s3_addr, true);
    let url = versioned(upstream, "k.jpg");

    for expected_hits in [1, 2] {
        let image = cache.get("mtg", "normal", "k", &url).await.expect("stale");
        assert_eq!(image.bytes, b"STALE");
        assert_eq!(
            hits.load(Ordering::SeqCst),
            expected_hits,
            "a transient failure is retried on the next view"
        );
    }
    assert_eq!(s3.puts.load(Ordering::SeqCst), 0, "nothing overwritten");
    assert_eq!(s3.object(KEY).expect("object").0, b"STALE");
    assert_eq!(s3.object_version(KEY).as_deref(), Some("1699999999"));
}

#[tokio::test]
async fn a_bucket_refresh_refused_is_remembered_without_poisoning_the_asset() {
    let (upstream, hits) = spawn_counting_server(403, u64::MAX, Vec::new()).await;
    let (s3_addr, s3) = spawn_fake_s3().await;
    s3.insert_with(KEY, b"STALE", "image/jpeg", Some(CUR - 1), None);
    let cache = cache_with_bucket(&unique_tmp_dir("fr-b403"), s3_addr, true);
    let url = versioned(upstream, "k.jpg");

    for _ in 0..2 {
        let image = cache.get("mtg", "normal", "k", &url).await.expect("stale");
        assert_eq!(image.bytes, b"STALE", "an old image beats a 404");
    }
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "the refused refresh is negatively cached under its own key"
    );
    assert_eq!(s3.puts.load(Ordering::SeqCst), 0);

    // A plain miss on another key still asks the provider (its own negative entry).
    let other = cache
        .get("mtg", "normal", "other", &versioned(upstream, "o.jpg"))
        .await;
    assert!(matches!(other, Err(ImageError::Unavailable(s)) if s == StatusCode::FORBIDDEN));
    assert_eq!(hits.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn a_bucket_refresh_with_an_empty_body_keeps_the_object() {
    let (upstream, hits) = spawn_counting_server(500, 0, Vec::new()).await;
    let (s3_addr, s3) = spawn_fake_s3().await;
    s3.insert_with(KEY, b"GOOD", "image/jpeg", Some(CUR - 1), None);
    let cache = cache_with_bucket(&unique_tmp_dir("fr-bempty"), s3_addr, true);

    let image = cache
        .get("mtg", "normal", "k", &versioned(upstream, "k.jpg"))
        .await
        .expect("stale");
    assert_eq!(image.bytes, b"GOOD");
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert_eq!(s3.puts.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn an_unversioned_url_or_a_set_icon_never_refreshes_a_bucket_object() {
    let (upstream, hits) = spawn_counting_server(500, 0, b"NEW".to_vec()).await;
    let (s3_addr, s3) = spawn_fake_s3().await;
    // Unmarked with no Last-Modified: stale against any version — but there is none.
    s3.insert(KEY, b"KEPT", "image/jpeg");
    s3.insert_with(
        "mtg/sets/dsk.svg",
        b"<svg/>",
        "image/svg+xml",
        Some(1),
        None,
    );
    let cache = cache_with_bucket(&unique_tmp_dir("fr-bnone"), s3_addr, true);

    let image = cache
        .get("mtg", "normal", "k", &format!("http://{upstream}/k.jpg"))
        .await
        .expect("hit");
    assert_eq!(image.bytes, b"KEPT");
    let icon = cache
        .get_svg("mtg", "sets", "DSK", &versioned(upstream, "dsk.svg"))
        .await
        .expect("icon hit");
    assert_eq!(icon.bytes, b"<svg/>");
    assert_eq!(hits.load(Ordering::SeqCst), 0);
    assert_eq!(s3.puts.load(Ordering::SeqCst), 0);
}

// ---------------------------------------------------------------- disk

/// `dir/<rel>`, written with `bytes` and (optionally) `mtime` as epoch seconds.
fn seed_file(dir: &Path, rel: &str, bytes: &[u8], mtime: Option<u64>) -> PathBuf {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    std::fs::write(&path, bytes).expect("seed file");
    if let Some(secs) = mtime {
        set_mtime(&path, secs);
    }
    path
}

fn set_mtime(path: &Path, secs: u64) {
    std::fs::File::options()
        .write(true)
        .open(path)
        .expect("open")
        .set_modified(UNIX_EPOCH + Duration::from_secs(secs))
        .expect("set mtime");
}

fn mtime(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .expect("mtime")
        .duration_since(UNIX_EPOCH)
        .expect("after epoch")
        .as_secs()
}

fn disk_cache(dir: &Path) -> ImageCache {
    ImageCache::new(dir.to_path_buf(), Client::new(), false)
}

#[tokio::test]
async fn a_disk_write_marks_the_file_with_its_version() {
    let (upstream, _) = spawn_counting_server(500, 0, b"ART".to_vec()).await;
    let dir = unique_tmp_dir("fr-dwrite");
    disk_cache(&dir)
        .get("mtg", "normal", "k", &versioned(upstream, "k.jpg"))
        .await
        .expect("miss");
    assert_eq!(mtime(&dir.join(KEY)), CUR);

    // An unversioned write keeps its write time.
    disk_cache(&dir)
        .get("mtg", "normal", "u", &format!("http://{upstream}/u.jpg"))
        .await
        .expect("miss");
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("now")
        .as_secs();
    assert!(mtime(&dir.join("mtg/normal/u.jpg")) + 60 >= now);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_disk_file_at_or_after_the_version_is_served() {
    for recorded in [CUR, CUR + 5] {
        let (upstream, hits) = spawn_counting_server(500, 0, b"NEW".to_vec()).await;
        let dir = unique_tmp_dir("fr-dfresh");
        seed_file(&dir, KEY, b"KEPT", Some(recorded));
        let image = disk_cache(&dir)
            .get("mtg", "normal", "k", &versioned(upstream, "k.jpg"))
            .await
            .expect("hit");
        assert_eq!(image.bytes, b"KEPT");
        assert_eq!(hits.load(Ordering::SeqCst), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[tokio::test]
async fn an_older_disk_file_is_refreshed_and_remarked() {
    let (upstream, hits) = spawn_counting_server(500, 0, b"HIGH-RES".to_vec()).await;
    let dir = unique_tmp_dir("fr-dolder");
    let path = seed_file(&dir, KEY, b"LOW-RES", Some(CUR - 1));
    let cache = disk_cache(&dir);
    let url = versioned(upstream, "k.jpg");

    let image = cache
        .get("mtg", "normal", "k", &url)
        .await
        .expect("refresh");
    assert_eq!(image.bytes, b"HIGH-RES");
    assert_eq!(std::fs::read(&path).expect("file"), b"HIGH-RES");
    assert_eq!(mtime(&path), CUR);

    let again = cache.get("mtg", "normal", "k", &url).await.expect("hit");
    assert_eq!(again.bytes, b"HIGH-RES");
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "the next view is a plain hit"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_disk_refresh_failing_transiently_serves_the_stale_file() {
    let (upstream, hits) = spawn_counting_server(502, u64::MAX, Vec::new()).await;
    let dir = unique_tmp_dir("fr-d5xx");
    let path = seed_file(&dir, KEY, b"STALE", Some(CUR - 1));
    let cache = disk_cache(&dir);

    let image = cache
        .get("mtg", "normal", "k", &versioned(upstream, "k.jpg"))
        .await
        .expect("stale");
    assert_eq!(image.bytes, b"STALE");
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert_eq!(std::fs::read(&path).expect("file"), b"STALE");
    assert_eq!(mtime(&path), CUR - 1, "the file is untouched");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_disk_refresh_refused_is_remembered_without_poisoning_the_asset() {
    let (upstream, hits) = spawn_counting_server(403, u64::MAX, Vec::new()).await;
    let dir = unique_tmp_dir("fr-d403");
    seed_file(&dir, KEY, b"STALE", Some(CUR - 1));
    let cache = disk_cache(&dir);
    let url = versioned(upstream, "k.jpg");

    for _ in 0..2 {
        let image = cache.get("mtg", "normal", "k", &url).await.expect("stale");
        assert_eq!(image.bytes, b"STALE");
    }
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "the refusal is negatively cached"
    );

    let other = cache
        .get("mtg", "normal", "other", &versioned(upstream, "o.jpg"))
        .await;
    assert!(matches!(other, Err(ImageError::Unavailable(s)) if s == StatusCode::FORBIDDEN));
    assert_eq!(hits.load(Ordering::SeqCst), 2, "a plain miss is unaffected");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_disk_refresh_with_an_empty_body_keeps_the_file() {
    let (upstream, hits) = spawn_counting_server(500, 0, Vec::new()).await;
    let dir = unique_tmp_dir("fr-dempty");
    let path = seed_file(&dir, KEY, b"GOOD", Some(CUR - 1));
    let image = disk_cache(&dir)
        .get("mtg", "normal", "k", &versioned(upstream, "k.jpg"))
        .await
        .expect("stale");
    assert_eq!(image.bytes, b"GOOD");
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert_eq!(std::fs::read(&path).expect("file"), b"GOOD");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn an_unversioned_url_or_a_set_icon_never_refreshes_a_disk_file() {
    let (upstream, hits) = spawn_counting_server(500, 0, b"NEW".to_vec()).await;
    let dir = unique_tmp_dir("fr-dnone");
    seed_file(&dir, KEY, b"KEPT", Some(1000));
    seed_file(&dir, "mtg/sets/dsk.svg", b"<svg/>", Some(1000));
    let cache = disk_cache(&dir);

    let image = cache
        .get("mtg", "normal", "k", &format!("http://{upstream}/k.jpg"))
        .await
        .expect("hit");
    assert_eq!(image.bytes, b"KEPT");
    let icon = cache
        .get_svg("mtg", "sets", "DSK", &versioned(upstream, "dsk.svg"))
        .await
        .expect("icon hit");
    assert_eq!(icon.bytes, b"<svg/>");
    assert_eq!(hits.load(Ordering::SeqCst), 0);
    let _ = std::fs::remove_dir_all(&dir);
}
