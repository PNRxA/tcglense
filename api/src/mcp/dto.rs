//! The compact shapes the MCP tools answer with. Assistants pay per token, so these carry
//! what an assistant needs to identify a printing, show it to the user and act on it — not
//! the full `Card` payload the REST listings use.

use serde::Serialize;

use crate::handlers::shared::{CardResponse, CollectionQuantities};

/// Cut `text` to at most `max` characters, ending in an ellipsis when it was cut (on a char
/// boundary, never mid-codepoint). Assistants pay per token, and the first sentence carries
/// the meaning — shared by the art-tag descriptions and `list_decks`' deck descriptions.
pub fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let kept: String = text.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", kept.trim_end())
}

/// One printing of a card, as the search, printings and collection tools report it
/// (`search_cards`, `list_printings`, `add_cards` / `remove_cards`); the decklist and
/// product tools use the compact [`CardLine`].
#[derive(Debug, Clone, Serialize)]
pub struct CardSummary {
    /// The card's external id — the `card_id` every other tool takes.
    pub id: String,
    pub name: String,
    pub set_code: String,
    pub set_name: String,
    pub collector_number: String,
    pub rarity: Option<String>,
    /// Market price of a regular copy, USD, as a decimal string.
    pub usd: Option<String>,
    /// Market price of a foil copy, USD, as a decimal string.
    pub usd_foil: Option<String>,
    /// An absolute link to the card's image (`null` when it has none).
    pub image_url: Option<String>,
    /// An absolute link to the card's page on the site.
    pub url: String,
}

/// A card inside a decklist or a product's card list — cheaper than [`CardSummary`]: no
/// image or page link (search_cards / list_printings give those), just what identifies the
/// printing and what a deck builder reads off it.
#[derive(Debug, Clone, Serialize)]
pub struct CardLine {
    /// The card's external id — the `card_id` every other tool takes.
    pub id: String,
    pub name: String,
    pub set_code: String,
    pub collector_number: String,
    pub type_line: Option<String>,
    pub mana_cost: Option<String>,
    /// Market price of a regular copy, USD, as a decimal string.
    pub usd: Option<String>,
    /// Market price of a foil copy, USD, as a decimal string.
    pub usd_foil: Option<String>,
}

impl From<CardResponse> for CardLine {
    fn from(card: CardResponse) -> Self {
        Self {
            id: card.id,
            name: card.name,
            set_code: card.set_code,
            collector_number: card.collector_number,
            type_line: card.type_line,
            mana_cost: card.mana_cost,
            usd: card.prices.usd,
            usd_foil: card.prices.usd_foil,
        }
    }
}

/// Builds the absolute links the tools carry (a [`CardSummary`]'s image and card page, and
/// the deck, precon, sealed-product, set, drop, release-calendar, keyword-glossary and
/// price-alert pages, a tracked life-counter game's page and the public profile, collection,
/// wish-list and deck pages), from `PUBLIC_SITE_URL` (a bare origin — config
/// load normalises it to no trailing slash).
#[derive(Debug, Clone)]
pub struct Links {
    base: String,
}

impl Links {
    pub fn new(public_site_url: &str) -> Self {
        Self {
            base: public_site_url.trim_end_matches('/').to_string(),
        }
    }

    /// The image proxy: `GET /api/games/{game}/cards/{id}/image?size=normal`.
    pub fn image(&self, game: &str, id: &str) -> String {
        format!(
            "{}/api/games/{}/cards/{}/image?size=normal",
            self.base,
            encode_segment(game),
            encode_segment(id)
        )
    }

    /// The SPA's card page: `/cards/{game}/cards/{id}` (`web/src/router/index.ts`).
    pub fn card_page(&self, game: &str, id: &str) -> String {
        format!(
            "{}/cards/{}/cards/{}",
            self.base,
            encode_segment(game),
            encode_segment(id)
        )
    }

    /// The SPA's deck page: `/decks/{game}/{deck_id}` (`web/src/router/index.ts`).
    pub fn deck_page(&self, game: &str, deck_id: i32) -> String {
        format!("{}/decks/{}/{deck_id}", self.base, encode_segment(game))
    }

    /// The SPA's precon page: `/decks/{game}/precons/{slug}` (`web/src/router/index.ts`).
    pub fn precon_page(&self, game: &str, slug: &str) -> String {
        format!(
            "{}/decks/{}/precons/{}",
            self.base,
            encode_segment(game),
            encode_segment(slug)
        )
    }

    /// The SPA's set page: `/cards/{game}/sets/{code}`.
    pub fn set_page(&self, game: &str, code: &str) -> String {
        format!(
            "{}/cards/{}/sets/{}",
            self.base,
            encode_segment(game),
            encode_segment(code)
        )
    }

    /// A Secret Lair drop on its set page: `/cards/{game}/sets/{code}?drop={title}` — the
    /// link the release calendar's own drop entries use (`entryPath` in
    /// `web/src/lib/releases.ts`), which opens the set page's by-drop view at that drop.
    pub fn drop_page(&self, game: &str, set_code: &str, title: &str) -> String {
        format!(
            "{}?drop={}",
            self.set_page(game, set_code),
            encode_segment(title)
        )
    }

    /// The SPA's release calendar for a game: `/releases/{game}`.
    pub fn releases_page(&self, game: &str) -> String {
        format!("{}/releases/{}", self.base, encode_segment(game))
    }

    /// A keyword's glossary page: `/keywords/{game}/{slug}`.
    pub fn keyword_page(&self, game: &str, slug: &str) -> String {
        format!(
            "{}/keywords/{}/{}",
            self.base,
            encode_segment(game),
            encode_segment(slug)
        )
    }

    /// The SPA's sealed-product page: `/sealed/{game}/{id}` (`web/src/router/index.ts`) —
    /// our page, never the provider link a `ProductResponse` carries.
    pub fn product_page(&self, game: &str, id: &str) -> String {
        format!(
            "{}/sealed/{}/{}",
            self.base,
            encode_segment(game),
            encode_segment(id)
        )
    }

    /// The SPA's page for one tracked life-counter game: `/tools/{game}/life/{id}`
    /// (`web/src/router/index.ts`, route `life-session`).
    pub fn life_game(&self, game: &str, id: i32) -> String {
        format!("{}/tools/{}/life/{id}", self.base, encode_segment(game))
    }

    /// The app page where the user manages price alerts and sets up their delivery
    /// channels: `/alerts`.
    pub fn alerts_page(&self) -> String {
        format!("{}/alerts", self.base)
    }

    /// A user's public profile: `/u/{handle}` (`web/src/router/index.ts`, `public-profile`).
    pub fn public_profile_page(&self, handle: &str) -> String {
        format!("{}/u/{}", self.base, encode_segment(handle))
    }

    /// A user's public collection for a game: `/u/{handle}/{game}` (`public-collection`).
    pub fn public_collection_page(&self, handle: &str, game: &str) -> String {
        format!(
            "{}/u/{}/{}",
            self.base,
            encode_segment(handle),
            encode_segment(game)
        )
    }

    /// A user's public wish list for a game: `/u/{handle}/wishlist/{game}`
    /// (`public-wishlist`).
    pub fn public_wishlist_page(&self, handle: &str, game: &str) -> String {
        format!(
            "{}/u/{}/wishlist/{}",
            self.base,
            encode_segment(handle),
            encode_segment(game)
        )
    }

    /// A public deck: `/u/{handle}/decks/{deck_id}` (`public-deck`).
    pub fn public_deck_page(&self, handle: &str, deck_id: i32) -> String {
        format!("{}/u/{}/decks/{deck_id}", self.base, encode_segment(handle))
    }

    /// Summarise one catalog card.
    pub fn summary(&self, game: &str, card: CardResponse) -> CardSummary {
        let image_url = card.has_image.then(|| self.image(game, &card.id));
        let url = self.card_page(game, &card.id);
        CardSummary {
            id: card.id,
            name: card.name,
            set_code: card.set_code,
            set_name: card.set_name,
            collector_number: card.collector_number,
            rarity: card.rarity,
            usd: card.prices.usd,
            usd_foil: card.prices.usd_foil,
            image_url,
            url,
        }
    }
}

/// Percent-encode one URL path segment: RFC 3986 unreserved characters pass, everything
/// else becomes `%XX` (card ids are UUIDs or slugs in practice; this keeps an odd one from
/// breaking the link).
fn encode_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Held counts of one card on one list.
#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct Counts {
    /// Regular (non-foil) copies.
    pub quantity: i32,
    /// Foil copies.
    pub foil_quantity: i32,
}

impl From<&CollectionQuantities> for Counts {
    fn from(q: &CollectionQuantities) -> Self {
        Self {
            quantity: q.quantity,
            foil_quantity: q.foil_quantity,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_absolute_and_encoded() {
        let links = Links::new("https://cards.example");
        assert_eq!(
            links.image("mtg", "abc-123"),
            "https://cards.example/api/games/mtg/cards/abc-123/image?size=normal"
        );
        assert_eq!(
            links.card_page("mtg", "a b/c"),
            "https://cards.example/cards/mtg/cards/a%20b%2Fc"
        );
        assert_eq!(
            links.deck_page("mtg", 42),
            "https://cards.example/decks/mtg/42"
        );
        assert_eq!(
            links.precon_page("mtg", "a b/c"),
            "https://cards.example/decks/mtg/precons/a%20b%2Fc"
        );
        assert_eq!(
            links.product_page("m tg", "900001"),
            "https://cards.example/sealed/m%20tg/900001"
        );
        assert_eq!(
            links.life_game("mtg", 42),
            "https://cards.example/tools/mtg/life/42"
        );
        assert_eq!(
            links.set_page("mtg", "fdn"),
            "https://cards.example/cards/mtg/sets/fdn"
        );
        assert_eq!(
            links.drop_page("mtg", "sld", "Bob Ross & Friends"),
            "https://cards.example/cards/mtg/sets/sld?drop=Bob%20Ross%20%26%20Friends"
        );
        assert_eq!(
            links.releases_page("mtg"),
            "https://cards.example/releases/mtg"
        );
        assert_eq!(
            links.keyword_page("mtg", "first-strike"),
            "https://cards.example/keywords/mtg/first-strike"
        );
        assert_eq!(links.alerts_page(), "https://cards.example/alerts");
    }

    #[test]
    fn public_sharing_links_are_absolute_and_encoded() {
        let links = Links::new("https://cards.example/");
        assert_eq!(
            links.public_profile_page("alice-0001"),
            "https://cards.example/u/alice-0001"
        );
        assert_eq!(
            links.public_collection_page("alice-0001", "mtg"),
            "https://cards.example/u/alice-0001/mtg"
        );
        assert_eq!(
            links.public_wishlist_page("alice-0001", "mtg"),
            "https://cards.example/u/alice-0001/wishlist/mtg"
        );
        assert_eq!(
            links.public_deck_page("a b", 7),
            "https://cards.example/u/a%20b/decks/7"
        );
    }

    #[test]
    fn long_text_is_cut_on_a_char_boundary() {
        assert_eq!(truncate_chars("short", 10), "short");
        let exact = "é".repeat(10);
        assert_eq!(truncate_chars(&exact, 10), exact);
        let cut = truncate_chars(&"é".repeat(60), 10);
        assert_eq!(cut.chars().count(), 10);
        assert!(cut.ends_with('…'));
    }
}
