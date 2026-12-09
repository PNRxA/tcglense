//! The disk store's file I/O: read a cached file with its freshness, and publish one
//! (temp file + atomic rename) marked with its image version.
//!
//! The recorded version of a file is its mtime ([`super::freshness`]): a file written for a
//! `Some(version)` gets `version` (epoch seconds) as its mtime **before** the rename, so the
//! rename publishes an already-marked file. If setting the mtime fails it is ignored — the
//! file then carries "now", which is ≥ the version, so it reads as fresh. A file written for
//! a `None` version keeps its write time. Each read/write is one blocking-pool hop (as
//! `tokio::fs::read`/`write` already were), so no syscall runs on the async runtime.

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::freshness;

/// Monotonic counter giving each in-flight download a unique temp filename.
static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// A cached file, judged against the current image version.
pub(super) enum DiskCopy {
    Fresh(Vec<u8>),
    /// Recorded strictly before `current` — serve it only if the refresh fails.
    Stale {
        bytes: Vec<u8>,
        current: u64,
    },
}

/// Read `path` and judge it against `current` (its mtime is only consulted when there is a
/// current version). `None` when the file can't be read — a miss.
pub(super) async fn read(path: &Path, current: Option<u64>) -> Option<DiskCopy> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let mut file = File::open(&path).ok()?;
        let stale = current.filter(|_| freshness::file_is_stale(current, mtime_secs(&file)));
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).ok()?;
        Some(match stale {
            Some(current) => DiskCopy::Stale { bytes, current },
            None => DiskCopy::Fresh(bytes),
        })
    })
    .await
    .ok()
    .flatten()
}

/// The file's mtime as epoch seconds, if readable (and not before the epoch).
fn mtime_secs(file: &File) -> Option<u64> {
    let modified = file.metadata().ok()?.modified().ok()?;
    Some(modified.duration_since(UNIX_EPOCH).ok()?.as_secs())
}

/// Write `bytes` to `path` atomically: a temp file in `dir` (named after `stem`/`ext`),
/// marked with `version` as its mtime, then renamed over `path`. On a failed rename the
/// temp file is removed and the error returned (the caller decides whether a concurrent
/// writer's file is good enough).
pub(super) async fn publish(
    dir: &Path,
    path: &Path,
    stem: &str,
    ext: &str,
    bytes: &[u8],
    version: Option<u64>,
) -> io::Result<()> {
    tokio::fs::create_dir_all(dir).await?;
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!(".{stem}.{ext}.{seq}.tmp"));
    write_marked(tmp.clone(), bytes.to_vec(), version).await?;
    // Rename is atomic on one filesystem.
    if let Err(err) = tokio::fs::rename(&tmp, path).await {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(err);
    }
    Ok(())
}

/// Create `tmp` with `bytes` and, for a `Some(version)`, set its mtime to that version
/// (a failure to set it is ignored — see the module docs).
async fn write_marked(tmp: PathBuf, bytes: Vec<u8>, version: Option<u64>) -> io::Result<()> {
    tokio::task::spawn_blocking(move || {
        let mut file = File::create(&tmp)?;
        file.write_all(&bytes)?;
        if let Some(at) = version.and_then(version_time) {
            let _ = file.set_modified(at);
        }
        Ok(())
    })
    .await
    .map_err(io::Error::other)?
}

/// An image version (epoch seconds) as a file time; `None` if it doesn't fit.
fn version_time(version: u64) -> Option<SystemTime> {
    UNIX_EPOCH.checked_add(Duration::from_secs(version))
}
