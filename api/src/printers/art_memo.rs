//! The art crops custom slips printed lately, kept in memory. The SPA re-previews a slip as it
//! is typed, and the image cache may keep nothing (`CDN_MODE`: every read is a provider
//! request) or be a bucket round trip away, so without this each preview would fetch the same
//! crop again. Bounded by the bytes held, not only by the number of crops.
//!
//! Only a crop that decoded and is current is worth keeping — the caller's rule
//! ([`super::print::render_slip_for`]): never a failure, never a stale copy.

use std::{
    collections::VecDeque,
    sync::{Arc, LazyLock, Mutex, PoisonError},
};

/// All crops together (an `art_crop` is some 50–150 KB).
const MAX_TOTAL_BYTES: usize = 16 * 1024 * 1024;
/// One crop; a bigger one is fetched each time rather than pushing out many.
const MAX_CROP_BYTES: usize = MAX_TOTAL_BYTES / 8;
const MAX_CROPS: usize = 256;

/// The process's crops.
pub(super) static CROPS: LazyLock<ArtMemo> =
    LazyLock::new(|| ArtMemo::new(MAX_TOTAL_BYTES, MAX_CROP_BYTES, MAX_CROPS));

/// Whose crop, and which: the game, the image's cache key and its source URL (which carries the
/// provider's image version, so new art is a new key).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CropKey {
    pub game: String,
    pub cache_key: String,
    pub source_url: String,
}

struct Held {
    /// Least recently used first.
    crops: VecDeque<(CropKey, Arc<Vec<u8>>)>,
    bytes: usize,
}

pub(super) struct ArtMemo {
    held: Mutex<Held>,
    max_total: usize,
    max_crop: usize,
    max_crops: usize,
}

impl ArtMemo {
    fn new(max_total: usize, max_crop: usize, max_crops: usize) -> Self {
        Self {
            held: Mutex::new(Held {
                crops: VecDeque::new(),
                bytes: 0,
            }),
            max_total,
            max_crop,
            max_crops,
        }
    }

    pub fn get(&self, key: &CropKey) -> Option<Arc<Vec<u8>>> {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        let at = held.crops.iter().position(|(held, _)| held == key)?;
        let entry = held.crops.remove(at)?;
        let bytes = entry.1.clone();
        held.crops.push_back(entry);
        Some(bytes)
    }

    pub fn put(&self, key: CropKey, crop: Arc<Vec<u8>>) {
        if crop.len() > self.max_crop {
            return;
        }
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(at) = held.crops.iter().position(|(held, _)| *held == key)
            && let Some((_, old)) = held.crops.remove(at)
        {
            held.bytes -= old.len();
        }
        held.bytes += crop.len();
        held.crops.push_back((key, crop));
        while held.bytes > self.max_total || held.crops.len() > self.max_crops {
            let Some((_, oldest)) = held.crops.pop_front() else {
                break;
            };
            held.bytes -= oldest.len();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(card: &str, version: u32) -> CropKey {
        CropKey {
            game: "mtg".into(),
            cache_key: card.into(),
            source_url: format!("https://cards.scryfall.io/art_crop/{card}.jpg?{version}"),
        }
    }

    #[test]
    fn it_holds_a_bounded_number_of_bytes_and_drops_the_least_recently_used() {
        let memo = ArtMemo::new(10, 6, 3);
        let crop = |len: usize| Arc::new(vec![1; len]);
        memo.put(key("a", 1), crop(4));
        memo.put(key("b", 1), crop(4));
        assert!(memo.get(&key("a", 1)).is_some());
        // Over 10 bytes: b goes, a was used since.
        memo.put(key("c", 1), crop(4));
        assert!(memo.get(&key("b", 1)).is_none());
        assert!(memo.get(&key("a", 1)).is_some() && memo.get(&key("c", 1)).is_some());
        // The same key again replaces its bytes rather than counting twice.
        memo.put(key("a", 1), crop(5));
        assert!(memo.get(&key("c", 1)).is_some());
        assert_eq!(memo.held.lock().unwrap().bytes, 9);
        // Too big on its own: not kept, and nothing pushed out for it.
        memo.put(key("d", 1), crop(7));
        assert!(memo.get(&key("d", 1)).is_none() && memo.get(&key("a", 1)).is_some());
        // Many small ones are bounded by count.
        for n in 0..5 {
            memo.put(key("tiny", n), crop(1));
        }
        assert_eq!(memo.held.lock().unwrap().crops.len(), 3);
        // A new image version is another picture.
        assert!(memo.get(&key("tiny", 4)).is_some() && memo.get(&key("tiny", 9)).is_none());
    }
}
