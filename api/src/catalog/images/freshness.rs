//! When a stored copy of an image is stale — the one seam for the image-version rule.
//!
//! A Scryfall image URL ends in `?<unix-epoch-seconds>`, exactly the card's
//! `image_updated_at`; every bulk sync rewrites the stored `cards.image_*` URLs, so the
//! *current* version rides the `source_url` the cache is called with
//! ([`super::image_version`]). Each store records the version of the copy it holds — a
//! bucket object as `x-amz-meta-source-version` metadata (a legacy object only has its
//! `Last-Modified`), a disk file as its mtime — and a copy is stale iff it is **strictly
//! older** than the current version (`<`, never `!=`: versions are monotonic timestamps, so
//! two instances sharing a bucket, or a DB restored from an older snapshot, never fight by
//! re-fetching back and forth). A `None` current version (TCGplayer product URLs, set icons)
//! never makes anything stale. Each refresh attempt is remembered under [`refresh_key`],
//! bounding the provider to one request per asset version per negative-cache window.

use std::time::Duration;

/// How far past the current version an **unmarked** (legacy) bucket object's
/// `Last-Modified` must be to count as fresh. An object fetched between an image update and
/// our next catalog sync was fetched through the *old* URL, which Scryfall's CDN may still
/// have answered with the old bytes — so a store time just after the update proves nothing.
/// The margin costs one extra re-fetch for such objects, after which they carry exact
/// metadata; it applies to unmarked objects only, so it can never cause a re-fetch loop.
/// Disk has no such margin (see [`file_is_stale`]).
pub(super) const LEGACY_MARGIN: Duration = Duration::from_secs(2 * 24 * 60 * 60);

/// What a bucket object says about the image version it holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ObjectVersion {
    /// Written with `x-amz-meta-source-version`: the exact version.
    Marked(u64),
    /// Written before versions were recorded (or for an unversioned URL): only its
    /// `Last-Modified` as epoch seconds, if the store sent a parseable one.
    Unmarked(Option<u64>),
}

/// The staleness rule: a copy recorded at `recorded` is stale iff there is a current
/// version and the copy is strictly older than it.
pub(super) fn is_stale(current: Option<u64>, recorded: u64) -> bool {
    current.is_some_and(|cur| recorded < cur)
}

/// Whether a bucket object is stale against `current`: exact for a marked object; an
/// unmarked one is stale iff its `Last-Modified` is missing or earlier than
/// `current + LEGACY_MARGIN` ([`LEGACY_MARGIN`]).
pub(super) fn object_is_stale(current: Option<u64>, object: ObjectVersion) -> bool {
    match object {
        ObjectVersion::Marked(version) => is_stale(current, version),
        ObjectVersion::Unmarked(Some(stored_at)) => is_stale(
            current.map(|cur| cur.saturating_add(LEGACY_MARGIN.as_secs())),
            stored_at,
        ),
        ObjectVersion::Unmarked(None) => current.is_some(),
    }
}

/// Whether a disk file is stale against `current`, from its mtime (epoch seconds; `None`
/// when unreadable = fresh). No margin on disk: a legacy file's fetch-time mtime and a
/// marked file's version mtime are indistinguishable, and a margin would re-fetch on every
/// view until it elapsed — so the small legacy race [`LEGACY_MARGIN`] covers on the bucket
/// is accepted here.
pub(super) fn file_is_stale(current: Option<u64>, mtime: Option<u64>) -> bool {
    mtime.is_some_and(|mtime| is_stale(current, mtime))
}

/// The negative-cache key for a refresh attempt: the asset's cache identity plus the
/// version being fetched. **Every** attempt that reached the provider — success, failure or
/// an empty body — is remembered under it for the negative-cache window, so the provider is
/// asked at most once per (asset, version) per window per process and later views serve
/// whatever the store holds. Distinct from the identity itself so a refresh never turns a
/// servable stale copy into a cached "unavailable" (the bucket checks the plain key before
/// reading the store); a newer version is a new key, so it is refreshed straight away.
pub(super) fn refresh_key(identity: &str, current: u64) -> String {
    format!("{identity}?v={current}")
}

/// An epoch-seconds string: non-empty, ASCII digits only (no sign, no space), fitting a
/// `u64`. Shared by the URL query ([`super::image_version`]) and the bucket metadata.
pub(super) fn parse_epoch(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// An HTTP date (`Last-Modified`, RFC 7231 IMF-fixdate such as
/// `Sun, 06 Nov 1994 08:49:37 GMT`) as epoch seconds; `None` if unparseable or pre-epoch.
pub(super) fn parse_http_date(text: &str) -> Option<u64> {
    let date = chrono::DateTime::parse_from_rfc2822(text.trim()).ok()?;
    u64::try_from(date.timestamp()).ok()
}

#[cfg(test)]
mod tests {
    use super::{
        LEGACY_MARGIN, ObjectVersion, file_is_stale, is_stale, object_is_stale, parse_epoch,
        parse_http_date, refresh_key,
    };

    const CUR: u64 = 1_700_000_000;

    #[test]
    fn stale_means_strictly_older_and_none_is_never_stale() {
        assert!(is_stale(Some(CUR), CUR - 1));
        assert!(!is_stale(Some(CUR), CUR), "equal is fresh");
        assert!(
            !is_stale(Some(CUR), CUR + 1),
            "newer is fresh: `<`, never `!=`"
        );
        assert!(!is_stale(None, 0), "no current version never refreshes");
    }

    #[test]
    fn a_marked_object_is_exact() {
        assert!(object_is_stale(Some(CUR), ObjectVersion::Marked(CUR - 1)));
        assert!(!object_is_stale(Some(CUR), ObjectVersion::Marked(CUR)));
        assert!(!object_is_stale(Some(CUR), ObjectVersion::Marked(CUR + 1)));
        assert!(!object_is_stale(None, ObjectVersion::Marked(0)));
    }

    #[test]
    fn an_unmarked_object_needs_the_legacy_margin() {
        let margin = LEGACY_MARGIN.as_secs();
        let unmarked = |at| ObjectVersion::Unmarked(Some(at));
        assert!(
            object_is_stale(Some(CUR), unmarked(CUR)),
            "just after proves nothing"
        );
        assert!(object_is_stale(Some(CUR), unmarked(CUR + margin - 1)));
        assert!(!object_is_stale(Some(CUR), unmarked(CUR + margin)));
        assert!(object_is_stale(Some(CUR), ObjectVersion::Unmarked(None)));
        assert!(!object_is_stale(None, ObjectVersion::Unmarked(None)));
        assert!(!object_is_stale(None, unmarked(0)));
        assert!(
            object_is_stale(Some(u64::MAX), unmarked(u64::MAX - 1)),
            "saturates, never overflows"
        );
    }

    #[test]
    fn a_file_uses_its_mtime_without_a_margin() {
        assert!(file_is_stale(Some(CUR), Some(CUR - 1)));
        assert!(!file_is_stale(Some(CUR), Some(CUR)));
        assert!(!file_is_stale(Some(CUR), Some(CUR + 1)));
        assert!(
            !file_is_stale(Some(CUR), None),
            "an unreadable mtime is fresh"
        );
        assert!(!file_is_stale(None, Some(0)));
    }

    #[test]
    fn the_refresh_key_is_distinct_per_version() {
        assert_eq!(
            refresh_key("mtg/large/abc.jpg", CUR),
            "mtg/large/abc.jpg?v=1700000000"
        );
        assert_ne!(refresh_key("a", 1), refresh_key("a", 2));
    }

    #[test]
    fn epoch_strings_are_plain_digits_fitting_a_u64() {
        assert_eq!(parse_epoch("1796326857"), Some(1_796_326_857));
        assert_eq!(parse_epoch("0"), Some(0));
        assert_eq!(parse_epoch(""), None);
        assert_eq!(parse_epoch("+17"), None);
        assert_eq!(parse_epoch(" 17"), None);
        assert_eq!(parse_epoch("17a"), None);
        assert_eq!(parse_epoch("-1"), None);
        assert_eq!(parse_epoch("99999999999999999999"), None, "overflow");
    }

    #[test]
    fn http_dates_parse_to_epoch_seconds() {
        assert_eq!(
            parse_http_date("Sun, 06 Nov 1994 08:49:37 GMT"),
            Some(784_111_777)
        );
        assert_eq!(parse_http_date("Tue, 14 Nov 2023 22:13:20 GMT"), Some(CUR));
        assert_eq!(
            parse_http_date("Tue, 14 Nov 2023 22:13:20 +0000"),
            Some(CUR)
        );
        assert_eq!(parse_http_date("yesterday"), None);
        assert_eq!(parse_http_date(""), None);
        assert_eq!(
            parse_http_date("Wed, 31 Dec 1969 23:59:59 GMT"),
            None,
            "pre-epoch"
        );
    }
}
