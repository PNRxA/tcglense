//! The rendered raster of one card on one panel — the one core behind the device's raster
//! read and the user's preview, so the page shows exactly what the display will.
//!
//! No DB connection is held across slow work: the caller has already loaded the card row, the
//! image comes through the lazy image cache, and the render runs on the shared render pool.

use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex},
};

use super::{
    panel::Panel,
    render::{self, RENDER_VERSION},
};
use crate::{
    entities::card,
    error::AppError,
    handlers::{
        catalog::{CardFaceImage, card_face_image, fetch_card_face_image},
        shared::stored_faces,
    },
    printers::{print::on_render_pool, render::art::ArtImage},
    state::AppState,
};

/// Rasters kept for reuse, so a chunked read (or a preview followed by the device's fetch)
/// renders once. Keyed on the image's versioned provider URL — which names the card, the face
/// and the image version at once — the panel and [`RENDER_VERSION`]. Only finished renders of the
/// image that URL names are kept: a failed fetch, and an older copy the image cache fell back to
/// ([`CachedImage::stale`](crate::catalog::images::CachedImage)), leave nothing here. Bounded by count (a raster is at most
/// 250 KB, 48 KB on the reference panels) and cleared wholesale when full.
static MEMO: LazyLock<Mutex<HashMap<MemoKey, Arc<Vec<u8>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
const MEMO_CAPACITY: usize = 64;

type MemoKey = (String, Panel, u32);

/// The image `face` of `card` would show: `422` for a face the card doesn't have, `422` with
/// `code: no_image` when there is no image to show (a display never falls back to text).
///
/// Face `0` is the card itself, or a multi-faced card's front; a split or adventure card has
/// one shared image, so its other half has none of its own.
pub fn require_image(card: &card::Model, face: i32) -> Result<CardFaceImage, AppError> {
    let faces = stored_faces(card).len().max(1);
    let index = usize::try_from(face).ok().filter(|index| *index < faces);
    let Some(index) = index else {
        return Err(AppError::Validation(format!(
            "face must be between 0 and {}",
            faces - 1
        )));
    };
    card_face_image(card, (index > 0).then_some(index)).ok_or_else(|| AppError::CodedValidation {
        code: "no_image",
        message: "this card has no image to show".to_string(),
    })
}

fn unavailable() -> AppError {
    AppError::ServiceUnavailable("the card image could not be fetched just now".to_string())
}

/// `card`'s `face` rendered for `panel`. The refusals of [`require_image`], and `503` when the
/// image can't be had right now. Nothing is remembered *here* about a failure, but the image
/// cache remembers a provider's definitive refusal (a 4xx) for `images::NEGATIVE_TTL`.
pub async fn raster_for(
    state: &AppState,
    card: &card::Model,
    face: i32,
    panel: Panel,
) -> Result<Arc<Vec<u8>>, AppError> {
    let image = require_image(card, face)?;
    let key: MemoKey = (image.source_url().to_string(), panel, RENDER_VERSION);
    if let Some(raster) = MEMO.lock().ok().and_then(|memo| memo.get(&key).cloned()) {
        return Ok(raster);
    }
    let fetched = fetch_card_face_image(state, &card.game, &image)
        .await
        .map_err(|err| {
            tracing::warn!(card = %card.external_id, error = %err, "card display image unavailable");
            unavailable()
        })?;
    let stale = fetched.stale;
    let rendered = on_render_pool(move || {
        ArtImage::decode(&fetched.bytes).map(|art| render::render(&art, panel))
    })
    .await?;
    let Some(raster) = rendered else {
        tracing::warn!(card = %card.external_id, "card display image does not decode");
        return Err(unavailable());
    };
    let raster = Arc::new(raster);
    // A stale copy is not the image the key names: kept, it would outlive the image cache's own
    // recovery.
    if !stale && let Ok(mut memo) = MEMO.lock() {
        if memo.len() >= MEMO_CAPACITY {
            memo.clear();
        }
        memo.insert(key, raster.clone());
    }
    Ok(raster)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::printers::render::content::tests::card_row;

    const IMAGE: &str = "https://cards.scryfall.io/large/front/a/b/ab.webp?1";

    fn refusal(card: &card::Model, face: i32) -> Option<&'static str> {
        match require_image(card, face) {
            Ok(_) => None,
            Err(AppError::CodedValidation { code, .. }) => Some(code),
            Err(AppError::Validation(_)) => Some("face"),
            Err(_) => Some("other"),
        }
    }

    #[test]
    fn a_face_out_of_range_and_a_card_without_an_image_are_refused_apart() {
        let mut card = card_row("Grizzly Bears");
        assert_eq!(refusal(&card, 0), Some("no_image"));
        assert_eq!(refusal(&card, 1), Some("face"));
        assert_eq!(refusal(&card, -1), Some("face"));
        card.image_normal = Some(IMAGE.into());
        assert_eq!(refusal(&card, 0), None);
        // Only a provider image is ever fetched.
        card.image_normal = Some("https://example.com/x.jpg".into());
        assert_eq!(refusal(&card, 0), Some("no_image"));
    }

    #[test]
    fn each_face_shows_its_own_image_and_a_shared_one_only_as_face_zero() {
        let back = IMAGE.replace("front", "back");
        let mut card = card_row("Front // Back");
        card.card_faces = Some(format!(
            r#"[{{"name":"Front","image_large":"{IMAGE}"}},{{"name":"Back","image_large":"{back}"}}]"#
        ));
        assert_eq!(require_image(&card, 0).ok().unwrap().source_url(), IMAGE);
        assert_eq!(require_image(&card, 1).ok().unwrap().source_url(), back);
        assert_eq!(refusal(&card, 2), Some("face"));

        let mut split = card_row("Fire // Ice");
        split.image_large = Some(IMAGE.into());
        split.card_faces = Some(r#"[{"name":"Fire"},{"name":"Ice"}]"#.into());
        assert_eq!(refusal(&split, 0), None);
        assert_eq!(refusal(&split, 1), Some("no_image"));
    }
}
