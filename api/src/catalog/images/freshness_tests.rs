//! Image-version refresh end to end, on both persisting stores: a stored copy strictly older
//! than the source URL's `?<epoch>` is re-fetched lazily on a live view and overwritten in
//! place; every refresh attempt (success or failure) is remembered under its own key for the
//! negative-cache window, so a stale copy costs at most one provider request per version per
//! window and a failed refresh or store write serves the stale copy; an unversioned URL and
//! a set icon never refresh. Bucket cases run against the fake S3
//! from `bucket_tests`, disk cases against a temp directory; the upstream is the counting
//! server from the `tests` module.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::{Client, StatusCode};

use super::bucket_tests::{VERSION_HEADER, bucket_at, cache_with_bucket, spawn_fake_s3};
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

/// A negative-cache window short enough to watch a refresh marker expire.
const SHORT_TTL: Duration = Duration::from_millis(250);
/// Comfortably past [`SHORT_TTL`].
const PAST_TTL: Duration = Duration::from_millis(400);

/// A bucket-store cache whose negative-cache window is `ttl`.
fn bucket_cache_ttl(dir: &Path, s3: std::net::SocketAddr, ttl: Duration) -> ImageCache {
    ImageCache::with_negative_ttl(dir.to_path_buf(), Client::new(), true, ttl)
        .with_bucket(Some(bucket_at(s3)))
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
        assert!(!image.stale);
        assert_eq!(hits.load(Ordering::SeqCst), 0);
        s3.assert_puts_settled(0).await;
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
    assert!(!image.stale);
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    s3.wait_for_puts(1).await;
    assert_eq!(s3.object(KEY).expect("object").0, b"HIGH-RES");
    assert_eq!(s3.object_version(KEY).as_deref(), Some("1700000000"));

    let again = cache.get("mtg", "normal", "k", &url).await.expect("hit");
    assert_eq!(again.bytes, b"HIGH-RES");
    assert!(!again.stale);
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "the next view is a plain hit"
    );
    s3.assert_puts_settled(1).await;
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
    assert!(!image.stale);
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
        assert!(!image.stale);
        s3.wait_for_puts(1).await;
        assert_eq!(s3.object_version(KEY).as_deref(), Some("1700000000"));
        let again = cache.get("mtg", "normal", "k", &url).await.expect("hit");
        assert_eq!(again.bytes, b"NEW");
        assert!(!again.stale);
        assert_eq!(hits.load(Ordering::SeqCst), 1, "refreshed exactly once");
    }
}

#[tokio::test]
async fn a_bucket_refresh_failing_transiently_is_tried_once_per_window() {
    let (upstream, hits) = spawn_counting_server(502, u64::MAX, Vec::new()).await;
    let (s3_addr, s3) = spawn_fake_s3().await;
    s3.insert_with(KEY, b"STALE", "image/jpeg", Some(CUR - 1), None);
    let cache = bucket_cache_ttl(&unique_tmp_dir("fr-b5xx"), s3_addr, SHORT_TTL);
    let url = versioned(upstream, "k.jpg");

    for _ in 0..2 {
        let image = cache.get("mtg", "normal", "k", &url).await.expect("stale");
        assert_eq!(image.bytes, b"STALE");
        assert!(image.stale);
    }
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "a transient failure is remembered too: no re-fetch per view"
    );
    s3.assert_puts_settled(0).await;
    assert_eq!(s3.object(KEY).expect("object").0, b"STALE");
    assert_eq!(s3.object_version(KEY).as_deref(), Some("1699999999"));

    // Past the window the refresh is tried once more.
    tokio::time::sleep(PAST_TTL).await;
    let image = cache.get("mtg", "normal", "k", &url).await.expect("stale");
    assert_eq!(image.bytes, b"STALE");
    assert!(image.stale);
    assert_eq!(hits.load(Ordering::SeqCst), 2);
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
        assert!(image.stale);
    }
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "the refused refresh is negatively cached under its own key"
    );
    s3.assert_puts_settled(0).await;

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
    let cache = bucket_cache_ttl(&unique_tmp_dir("fr-bempty"), s3_addr, SHORT_TTL);
    let url = versioned(upstream, "k.jpg");

    for _ in 0..2 {
        let image = cache.get("mtg", "normal", "k", &url).await.expect("stale");
        assert_eq!(image.bytes, b"GOOD");
        assert!(image.stale);
    }
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "an empty body is remembered too"
    );
    s3.assert_puts_settled(0).await;

    tokio::time::sleep(PAST_TTL).await;
    cache.get("mtg", "normal", "k", &url).await.expect("stale");
    assert_eq!(
        hits.load(Ordering::SeqCst),
        2,
        "tried again after the window"
    );
}

#[tokio::test]
async fn a_refresh_whose_put_fails_serves_the_stale_object_without_refetching() {
    let (upstream, hits) = spawn_counting_server(500, 0, b"NEW".to_vec()).await;
    let (s3_addr, s3) = spawn_fake_s3().await;
    s3.insert_with(KEY, b"STALE", "image/jpeg", Some(CUR - 1), None);
    s3.fail_put.store(500, Ordering::SeqCst);
    let cache = cache_with_bucket(&unique_tmp_dir("fr-bputfail"), s3_addr, true);
    let url = versioned(upstream, "k.jpg");

    let first = cache
        .get("mtg", "normal", "k", &url)
        .await
        .expect("refresh");
    assert_eq!(
        first.bytes, b"NEW",
        "the refreshed bytes are served that once"
    );
    assert!(!first.stale);
    s3.wait_for_puts(1).await;
    for _ in 0..2 {
        let image = cache.get("mtg", "normal", "k", &url).await.expect("stale");
        assert_eq!(
            image.bytes, b"STALE",
            "the store still holds the stale object"
        );
        assert!(image.stale);
    }
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "a write that never landed does not re-download per view"
    );
    s3.assert_puts_settled(1).await;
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
    assert!(!image.stale);
    let icon = cache
        .get_svg("mtg", "sets", "DSK", &versioned(upstream, "dsk.svg"))
        .await
        .expect("icon hit");
    assert_eq!(icon.bytes, b"<svg/>");
    assert_eq!(hits.load(Ordering::SeqCst), 0);
    s3.assert_puts_settled(0).await;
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
        assert!(!image.stale);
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
    assert!(!image.stale);
    assert_eq!(std::fs::read(&path).expect("file"), b"HIGH-RES");
    assert_eq!(mtime(&path), CUR);

    let again = cache.get("mtg", "normal", "k", &url).await.expect("hit");
    assert_eq!(again.bytes, b"HIGH-RES");
    assert!(!again.stale);
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "the next view is a plain hit"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A disk-store cache whose negative-cache window is `ttl`.
fn disk_cache_ttl(dir: &Path, ttl: Duration) -> ImageCache {
    ImageCache::with_negative_ttl(dir.to_path_buf(), Client::new(), false, ttl)
}

#[tokio::test]
async fn a_disk_refresh_failing_transiently_is_tried_once_per_window() {
    let (upstream, hits) = spawn_counting_server(502, u64::MAX, Vec::new()).await;
    let dir = unique_tmp_dir("fr-d5xx");
    let path = seed_file(&dir, KEY, b"STALE", Some(CUR - 1));
    let cache = disk_cache_ttl(&dir, SHORT_TTL);
    let url = versioned(upstream, "k.jpg");

    for _ in 0..2 {
        let image = cache.get("mtg", "normal", "k", &url).await.expect("stale");
        assert_eq!(image.bytes, b"STALE");
        assert!(image.stale);
    }
    assert_eq!(hits.load(Ordering::SeqCst), 1, "no re-fetch per view");
    assert_eq!(std::fs::read(&path).expect("file"), b"STALE");
    assert_eq!(mtime(&path), CUR - 1, "the file is untouched");

    tokio::time::sleep(PAST_TTL).await;
    cache.get("mtg", "normal", "k", &url).await.expect("stale");
    assert_eq!(
        hits.load(Ordering::SeqCst),
        2,
        "tried again after the window"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_newer_version_is_refreshed_straight_away() {
    // The refresh of `CUR` fails and is remembered; a later sync moves the version on,
    // which is a different refresh key, so the very next view fetches it.
    let (upstream, hits) = spawn_counting_server(502, 1, b"NEWER".to_vec()).await;
    let dir = unique_tmp_dir("fr-dnewer");
    seed_file(&dir, KEY, b"STALE", Some(CUR - 1));
    let cache = disk_cache(&dir);

    for _ in 0..2 {
        let image = cache
            .get("mtg", "normal", "k", &versioned(upstream, "k.jpg"))
            .await
            .expect("stale");
        assert_eq!(image.bytes, b"STALE");
        assert!(image.stale);
    }
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    let newer = format!("http://{upstream}/k.jpg?{}", CUR + 10);
    let image = cache
        .get("mtg", "normal", "k", &newer)
        .await
        .expect("refresh");
    assert_eq!(image.bytes, b"NEWER");
    assert!(!image.stale);
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    assert_eq!(mtime(&dir.join(KEY)), CUR + 10);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_disk_refresh_that_cannot_be_written_is_not_refetched_per_view() {
    // A 255-byte file name (the usual NAME_MAX) is readable, but its temp sibling
    // (`.<name>.<seq>.tmp`) is too long to create: the publish fails deterministically,
    // even as root.
    let (upstream, hits) = spawn_counting_server(500, 0, b"NEW".to_vec()).await;
    let dir = unique_tmp_dir("fr-dunwritable");
    let key = "k".repeat(251);
    let rel = format!("mtg/normal/{key}.jpg");
    let path = seed_file(&dir, &rel, b"STALE", Some(CUR - 1));
    let cache = disk_cache(&dir);
    let url = versioned(upstream, "k.jpg");

    let first = cache
        .get("mtg", "normal", &key, &url)
        .await
        .expect("refresh");
    assert_eq!(
        first.bytes, b"NEW",
        "the refreshed bytes are served that once"
    );
    assert!(!first.stale);
    for _ in 0..2 {
        let image = cache.get("mtg", "normal", &key, &url).await.expect("stale");
        assert_eq!(image.bytes, b"STALE", "the disk still holds the stale file");
        assert!(image.stale);
    }
    assert_eq!(hits.load(Ordering::SeqCst), 1, "no re-download per view");
    assert_eq!(std::fs::read(&path).expect("file"), b"STALE");
    let leftovers = std::fs::read_dir(path.parent().expect("dir"))
        .expect("read dir")
        .count();
    assert_eq!(leftovers, 1, "no temp file left behind");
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
        assert!(image.stale);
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
    let cache = disk_cache_ttl(&dir, SHORT_TTL);
    let url = versioned(upstream, "k.jpg");

    for _ in 0..2 {
        let image = cache.get("mtg", "normal", "k", &url).await.expect("stale");
        assert_eq!(image.bytes, b"GOOD");
        assert!(image.stale);
    }
    assert_eq!(
        hits.load(Ordering::SeqCst),
        1,
        "an empty body is remembered too"
    );
    assert_eq!(std::fs::read(&path).expect("file"), b"GOOD");

    tokio::time::sleep(PAST_TTL).await;
    cache.get("mtg", "normal", "k", &url).await.expect("stale");
    assert_eq!(
        hits.load(Ordering::SeqCst),
        2,
        "tried again after the window"
    );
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
    assert!(!image.stale);
    let icon = cache
        .get_svg("mtg", "sets", "DSK", &versioned(upstream, "dsk.svg"))
        .await
        .expect("icon hit");
    assert_eq!(icon.bytes, b"<svg/>");
    assert_eq!(hits.load(Ordering::SeqCst), 0);
    let _ = std::fs::remove_dir_all(&dir);
}
