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

/// One printing in a `compact: true` listing (`search_cards`, `list_printings`): a
/// [`CardSummary`] without `set_name`, `image_url` and `url` — the output's one
/// [`CardLinkTemplates`] rebuilds both links from `id`, and `set_code` names the set.
/// `no_image: true` (present only then) keeps what a non-compact `image_url: null` says: the
/// card has no image, so the image template does not apply to it.
#[derive(Debug, Clone, Serialize)]
pub struct CompactCard {
    /// The card's external id — the `card_id` every other tool takes.
    pub id: String,
    pub name: String,
    pub set_code: String,
    pub collector_number: String,
    pub rarity: Option<String>,
    /// Market price of a regular copy, USD, as a decimal string.
    pub usd: Option<String>,
    /// Market price of a foil copy, USD, as a decimal string.
    pub usd_foil: Option<String>,
    /// Set (to `true`) only when the card has no image.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub no_image: bool,
}

/// A listing row: the full [`CardSummary`] by default, the [`CompactCard`] with
/// `compact: true`. Untagged, so a default row serialises exactly as a `CardSummary` does.
#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum CardRow {
    Full(CardSummary),
    Compact(CompactCard),
}

/// The one top-level `links` object a `compact: true` listing carries in place of every
/// row's links: URL templates with a literal `{id}` placeholder for a row's `id`
/// ([`Links::card_templates`]; substituting an id gives exactly [`Links::card_page`] /
/// [`Links::image`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CardLinkTemplates {
    /// The card's page on the site.
    pub card_page: String,
    /// The card's image (only for a row without `no_image: true`).
    pub card_image: String,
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
/// the deck, binder, precon, sealed-product, set, drop, release-calendar, keyword-glossary and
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
        self.image_at(game, &encode_segment(id))
    }

    /// The SPA's card page: `/cards/{game}/cards/{id}` (`web/src/router/index.ts`).
    pub fn card_page(&self, game: &str, id: &str) -> String {
        self.card_page_at(game, &encode_segment(id))
    }

    /// [`Self::image`] with an already-encoded id segment (or the template's `{id}`).
    fn image_at(&self, game: &str, id_segment: &str) -> String {
        format!(
            "{}/api/games/{}/cards/{id_segment}/image?size=normal",
            self.base,
            encode_segment(game),
        )
    }

    /// [`Self::card_page`] with an already-encoded id segment (or the template's `{id}`).
    fn card_page_at(&self, game: &str, id_segment: &str) -> String {
        format!(
            "{}/cards/{}/cards/{id_segment}",
            self.base,
            encode_segment(game)
        )
    }

    /// The `links` templates of a `compact: true` listing: the card page and image links
    /// with a literal `{id}` where the (percent-encoded) card id goes — built by the same
    /// functions as the real links, so the two cannot drift.
    pub fn card_templates(&self, game: &str) -> CardLinkTemplates {
        CardLinkTemplates {
            card_page: self.card_page_at(game, "{id}"),
            card_image: self.image_at(game, "{id}"),
        }
    }

    /// One listing row: [`Self::summary`], or with `compact` the [`CompactCard`].
    pub fn row(&self, game: &str, card: CardResponse, compact: bool) -> CardRow {
        if !compact {
            return CardRow::Full(self.summary(game, card));
        }
        CardRow::Compact(CompactCard {
            no_image: !card.has_image,
            id: card.id,
            name: card.name,
            set_code: card.set_code,
            collector_number: card.collector_number,
            rarity: card.rarity,
            usd: card.prices.usd,
            usd_foil: card.prices.usd_foil,
        })
    }

    /// The SPA's deck page: `/decks/{game}/{deck_id}` (`web/src/router/index.ts`).
    pub fn deck_page(&self, game: &str, deck_id: i32) -> String {
        format!("{}/decks/{}/{deck_id}", self.base, encode_segment(game))
    }

    /// The SPA's binder page: `/binders/{game}/{binder_id}` (`web/src/router/index.ts`).
    pub fn binder_page(&self, game: &str, binder_id: i32) -> String {
        format!("{}/binders/{}/{binder_id}", self.base, encode_segment(game))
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

    /// A Comprehensive Rules entry's page: `/rules/{game}/{number}` (`702.19b`; a section or
    /// a three-digit rule is the same route).
    pub fn rule_page(&self, game: &str, number: &str) -> String {
        format!(
            "{}/rules/{}/{}",
            self.base,
            encode_segment(game),
            encode_segment(number)
        )
    }

    /// The SPA's rules search for a glossary term: `/rules/{game}?q={term}` — the rules
    /// page's own search box (`RulesView.vue`), where the term ranks first. A glossary
    /// term has no page of its own. Encoded like [`Self::drop_page`]'s query value.
    pub fn rules_search_page(&self, game: &str, term: &str) -> String {
        format!(
            "{}/rules/{}?q={}",
            self.base,
            encode_segment(game),
            encode_segment(term)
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

    /// The SPA's page for one league: `/tools/{game}/leagues/{id}` (`web/src/router/index.ts`,
    /// route `league`).
    pub fn league_page(&self, game: &str, id: i32) -> String {
        format!("{}/tools/{}/leagues/{id}", self.base, encode_segment(game))
    }

    /// The SPA's page for one online play table: `/tools/{game}/play/{code}`
    /// (`web/src/router/index.ts`, route `play-room`).
    pub fn play_room(&self, game: &str, code: &str) -> String {
        format!(
            "{}/tools/{}/play/{}",
            self.base,
            encode_segment(game),
            encode_segment(code)
        )
    }

    /// The app page where the user manages price alerts and sets up their delivery
    /// channels: `/alerts`.
    pub fn alerts_page(&self) -> String {
        format!("{}/alerts", self.base)
    }

    /// The app page where the user pairs and manages thermal printers: `/printers`.
    pub fn printers_page(&self) -> String {
        format!("{}/printers", self.base)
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
        assert_eq!(
            links.rule_page("mtg", "702.19b"),
            "https://cards.example/rules/mtg/702.19b"
        );
        assert_eq!(
            links.rules_search_page("mtg", "Active Player, Nonactive Player Order"),
            "https://cards.example/rules/mtg?q=Active%20Player%2C%20Nonactive%20Player%20Order"
        );
        assert_eq!(links.alerts_page(), "https://cards.example/alerts");
    }

    #[test]
    fn the_compact_templates_are_the_real_links_with_the_id_substituted() {
        let links = Links::new("https://cards.example/");
        let templates = links.card_templates("mtg");
        assert_eq!(
            templates,
            CardLinkTemplates {
                card_page: "https://cards.example/cards/mtg/cards/{id}".to_string(),
                card_image: "https://cards.example/api/games/mtg/cards/{id}/image?size=normal"
                    .to_string(),
            }
        );
        for id in ["0000579f-7b35-4ed3-b44c-db2a538066fe", "a b/c"] {
            let encoded = encode_segment(id);
            assert_eq!(
                templates.card_page.replace("{id}", &encoded),
                links.card_page("mtg", id)
            );
            assert_eq!(
                templates.card_image.replace("{id}", &encoded),
                links.image("mtg", id)
            );
        }
    }

    #[test]
    fn a_compact_row_drops_the_links_and_set_name_but_keeps_no_image() {
        let links = Links::new("https://cards.example");
        let card = |has_image: bool| CardResponse {
            has_image,
            ..CardResponse::from(crate::test_support::card_model(7))
        };
        let full = serde_json::to_value(links.row("mtg", card(true), false)).unwrap();
        assert_eq!(
            full,
            serde_json::to_value(links.summary("mtg", card(true))).unwrap(),
            "a default row is the CardSummary, byte for byte"
        );
        let compact = serde_json::to_value(links.row("mtg", card(true), true)).unwrap();
        for gone in ["image_url", "url", "set_name", "no_image"] {
            assert!(compact.get(gone).is_none(), "{gone}: {compact}");
        }
        assert_eq!(compact["id"], "ext-7");
        assert_eq!(compact["set_code"], "tst");
        let imageless = serde_json::to_value(links.row("mtg", card(false), true)).unwrap();
        assert_eq!(imageless["no_image"], true);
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
