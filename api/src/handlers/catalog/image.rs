//! Catalog image proxy: streams a card image (per face/size), downloading + caching it
//! on first request (`size=png` falls back to `large`). The URL allow-list is also reused by the set-icon proxy.

use axum::{
    extract::State,
    http::header,
    response::{IntoResponse, Response},
};

use crate::catalog::images::{CachedImage, ImageError};
use crate::entities::card;
use crate::error::AppError;
use crate::extract::{Path, Query};
use crate::handlers::shared::{load_card, require_game, stored_faces};
use crate::scryfall::model::StoredFace;
use crate::state::AppState;

use super::{IMAGE_CACHE_CONTROL, ImageParams, image_error_response};

/// `GET /api/games/{game}/cards/{id}/image?size=normal&face=0`
///
/// Streams the cached image, downloading + persisting it on first request. The format is
/// whatever the stored provider URL is (WebP for `small`/`large`/`art_crop`, JPEG for
/// `normal`, PNG for `png`) and the `Content-Type` says so. `size=png` falls back to the
/// `large` rendition when the card has no PNG or the provider definitively refuses it
/// (Scryfall stops PNG hotlinking after 1 January 2027) — see [`PNG_FALLBACK_SIZE`].
pub async fn card_image(
    State(state): State<AppState>,
    Path((game, id)): Path<(String, String)>,
    Query(params): Query<ImageParams>,
) -> Result<Response, AppError> {
    require_game(&game)?;
    let card = load_card(&state, &game, &id).await?;
    let size = normalize_size(params.size.as_deref());

    let mut fell_back = false;
    let image = match fetch_card_image(&state, &game, &card, &id, params.face, size).await {
        // One fallback step, to a fixed non-png size — it can't loop. A png the provider
        // refused is negatively cached under its own key, so later views skip the upstream
        // probe and go straight to the (cached) large rendition: no extra hit per view.
        Err(FetchFailure::NoSource(_) | FetchFailure::Image(ImageError::Unavailable(_)))
            if size == "png" =>
        {
            fell_back = true;
            fetch_card_image(&state, &game, &card, &id, params.face, PNG_FALLBACK_SIZE).await
        }
        other => other,
    }
    .map_err(|failure| match failure {
        FetchFailure::NoSource(err) => err,
        FetchFailure::Image(err) => image_error_response(err, "card", &id),
    })?;

    Ok((
        [
            (header::CONTENT_TYPE, image.content_type),
            (
                header::CACHE_CONTROL,
                if fell_back {
                    PNG_FALLBACK_CACHE_CONTROL
                } else {
                    IMAGE_CACHE_CONTROL
                },
            ),
        ],
        image.bytes,
    )
        .into_response())
}

/// The size `size=png` falls back to when no PNG can be served.
pub(super) const PNG_FALLBACK_SIZE: &str = "large";

/// `Cache-Control` for a `size=png` response that is really the fallback rendition:
/// short and **not** `immutable`, so a CDN/browser doesn't pin the substitute to the
/// `?size=png` URL for 30 days while the proxy re-probes the PNG after the negative-cache
/// window. 21600 s = 6 h = `catalog::images::NEGATIVE_TTL` (a test pins the two together).
/// A pre-set header wins over the router's cache-group layer (`handlers::cache`).
pub(super) const PNG_FALLBACK_CACHE_CONTROL: &str = "public, max-age=21600";

/// Why a card image couldn't be produced: no usable source URL (already an [`AppError`]),
/// or the image cache's error (mapped by [`image_error_response`] at the end).
enum FetchFailure {
    NoSource(AppError),
    Image(ImageError),
}

/// One card's (or one face's) art crop through the same lazy cache a live image view uses —
/// the thermal print's art (`printers::print`), one on-demand card at a time, never a bulk
/// path. `None` on any failure (no source, not allow-listed, upstream refused or unreachable):
/// the print goes text-only there.
pub(crate) async fn card_art_crop(
    state: &AppState,
    game: &str,
    card: &card::Model,
    face: Option<usize>,
) -> Option<CachedImage> {
    fetch_card_image(state, game, card, &card.external_id, face, "art_crop")
        .await
        .ok()
}

/// The art crop of the card itself (or its front face's), without fetching anything; `None`
/// when it has none (or none on the allow-list) — decided from the row alone.
pub(crate) fn card_art_image(card: &card::Model) -> Option<CardFaceImage> {
    let size = "art_crop";
    let (source_url, cache_key) = resolve_card_source(card, &card.external_id, None, size).ok()?;
    Some(CardFaceImage {
        size,
        cache_key,
        source_url,
    })
}

/// An image of a card — the whole face a card display shows (`crate::card_displays`), or the
/// art crop a custom slip prints ([`card_art_image`]) — resolved to its provider URL. The URL carries the provider's image version, so it names the pixels wanted;
/// the bytes fetched for it may still be an older copy ([`CachedImage::stale`]).
pub(crate) struct CardFaceImage {
    size: &'static str,
    cache_key: String,
    source_url: String,
}

impl CardFaceImage {
    pub(crate) fn source_url(&self) -> &str {
        &self.source_url
    }

    pub(crate) fn cache_key(&self) -> &str {
        &self.cache_key
    }

    /// Test seam: an art crop at any URL, past the allow-list (a loopback "provider").
    #[cfg(test)]
    pub(crate) fn art_crop_at(cache_key: &str, source_url: &str) -> Self {
        Self {
            size: "art_crop",
            cache_key: cache_key.to_string(),
            source_url: source_url.to_string(),
        }
    }
}

/// The stored whole-card sizes, best source for a card-sized panel first (`png` is last of the
/// big ones: the provider is retiring its hotlinking).
const FACE_IMAGE_SIZES: [&str; 4] = ["large", "normal", "png", "small"];

/// The best whole-card image of `card`'s `face` (`None` = the card's own, or its front face's),
/// without fetching anything; `None` when the card has none (or none on the allow-list).
pub(crate) fn card_face_image(card: &card::Model, face: Option<usize>) -> Option<CardFaceImage> {
    FACE_IMAGE_SIZES.into_iter().find_map(|size| {
        let (source_url, cache_key) =
            resolve_card_source(card, &card.external_id, face, size).ok()?;
        Some(CardFaceImage {
            size,
            cache_key,
            source_url,
        })
    })
}

/// Fetch a resolved [`CardFaceImage`] through the same lazy cache a live image view uses — one
/// on-demand card at a time, never a bulk path.
pub(crate) async fn fetch_card_face_image(
    state: &AppState,
    game: &str,
    image: &CardFaceImage,
) -> Result<CachedImage, ImageError> {
    state
        .images
        .get(game, image.size, &image.cache_key, &image.source_url)
        .await
}

/// Resolve the upstream URL (and a stable cache key) for the requested face/size and serve
/// it through the image cache.
async fn fetch_card_image(
    state: &AppState,
    game: &str,
    card: &card::Model,
    id: &str,
    face: Option<usize>,
    size: &'static str,
) -> Result<CachedImage, FetchFailure> {
    let (source_url, cache_key) =
        resolve_card_source(card, id, face, size).map_err(FetchFailure::NoSource)?;
    state
        .images
        .get(game, size, &cache_key, &source_url)
        .await
        .map_err(FetchFailure::Image)
}

/// The stored provider URL and cache key for `(face, size)`; `NotFound` when there is none
/// (or it isn't on the allow-list).
pub(super) fn resolve_card_source(
    card: &card::Model,
    id: &str,
    face: Option<usize>,
    size: &str,
) -> Result<(String, String), AppError> {
    let (source_url, cache_key) = match face {
        Some(idx) => {
            let face = stored_faces(card)
                .into_iter()
                .nth(idx)
                .ok_or_else(|| AppError::NotFound(format!("card '{id}' has no face {idx}")))?;
            let url = face_image_url(&face, size)
                .ok_or_else(|| AppError::NotFound("no image for that face/size".to_string()))?;
            (url, format!("{id}-f{idx}"))
        }
        None => {
            let url = card_image_url(card, size)
                .or_else(|| {
                    // Multi-faced cards have no top-level image; use the front face.
                    stored_faces(card)
                        .into_iter()
                        .next()
                        .and_then(|f| face_image_url(&f, size))
                })
                .ok_or_else(|| AppError::NotFound("no image for that card/size".to_string()))?;
            (url, id.to_string())
        }
    };

    // Defense-in-depth: only ever fetch from the provider CDN, so a bad stored URL
    // can't turn this public proxy into an SSRF. All images are Scryfall today.
    if !is_allowed_image_url(&source_url) {
        tracing::warn!(card = %id, url = %source_url, "refusing to proxy non-allowlisted image URL");
        return Err(AppError::NotFound("no image available".to_string()));
    }
    Ok((source_url, cache_key))
}

/// The image-URL host allow-list, shared with the fingerprint build. Defined next to
/// the downloader (`crate::catalog::images`) so both fetch paths guard the same hosts;
/// re-exported here for the proxy handlers (`super::image::is_allowed_image_url`) and
/// their tests.
pub(super) use crate::catalog::images::is_allowed_image_url;

/// Map a requested image size to a stored, allow-listed size (default `normal`).
pub(super) fn normalize_size(requested: Option<&str>) -> &'static str {
    match requested {
        Some("small") => "small",
        Some("large") => "large",
        Some("png") => "png",
        Some("art_crop") => "art_crop",
        _ => "normal",
    }
}

fn card_image_url(card: &card::Model, size: &str) -> Option<String> {
    match size {
        "small" => card.image_small.clone(),
        "large" => card.image_large.clone(),
        "png" => card.image_png.clone(),
        "art_crop" => card.image_art_crop.clone(),
        _ => card.image_normal.clone(),
    }
}

fn face_image_url(face: &StoredFace, size: &str) -> Option<String> {
    match size {
        "small" => face.image_small.clone(),
        "large" => face.image_large.clone(),
        "png" => face.image_png.clone(),
        "art_crop" => face.image_art_crop.clone(),
        _ => face.image_normal.clone(),
    }
}
