//! `get_card`'s provider ids and store links — a mirror of the card page's "Where to buy"
//! (`web/src/lib/buyLinks.ts`, issue #686). The SPA builds those links in the browser from
//! the `CardDetail` ids; an assistant has no SPA, so the tool builds the same URLs here, the
//! way `get_buy_list` mirrors `bulkBuy.ts` (`docs/invariants.md` § "External ids, shopping
//! lists and exports"). **Change both together**: a store's template, the id it deep-links
//! by, the name-search fallback (`buyLinksFor`), the name rule (`searchName`) and the
//! encoding (`encodeURIComponent`) are the SPA's, verbatim.
//!
//! Only a subset of the SPA's registry is mirrored: the two stores that deep-link to the
//! exact printing by its own id (TCGplayer, Cardmarket) and the other featured stores the
//! collapsed "Where to buy" card shows (Card Kingdom, MTG Mate) — enough for an assistant to
//! hand the user a link, without a copy of every regional store to keep in step. The ids
//! themselves ride beside the links, so a client can build any other store's.

use serde::Serialize;

use crate::handlers::shared::CardDetailResponse;

use super::super::buy_list::encode_uri_component;

/// The printing's own provider ids (`CardDetail`'s, issue #686); `null` / `[]` = the
/// provider does not list this printing.
#[derive(Debug, Serialize)]
pub struct StoreIds {
    /// TCGplayer product id (`tcgplayer.com/product/{id}`).
    pub tcgplayer_id: Option<i32>,
    /// TCGplayer product id of the etched printing, when it is a distinct product.
    pub tcgplayer_etched_id: Option<i32>,
    /// Cardmarket product id.
    pub cardmarket_id: Option<i32>,
    /// Gatherer multiverse ids, one per face.
    pub multiverse_ids: Vec<i32>,
    /// Magic Online ids (regular / foil) and the MTG Arena id.
    pub mtgo_id: Option<i32>,
    pub mtgo_foil_id: Option<i32>,
    pub arena_id: Option<i32>,
}

/// One store link.
#[derive(Debug, Serialize, PartialEq)]
pub struct BuyLink {
    pub store: &'static str,
    /// The store's region on the card page ("Global" or "Australia").
    pub region: &'static str,
    pub url: String,
    /// `true` = this exact printing's product page; `false` = a search for the card's name
    /// (every printing — the user picks the set there).
    pub exact_printing: bool,
}

/// Which `CardDetail` id a store's product page is keyed on.
#[derive(Clone, Copy)]
enum StoreId {
    Tcgplayer,
    Cardmarket,
}

/// One store of `buyLinks.ts`' `MTG_SECTIONS`, as the SPA spells it.
struct Store {
    name: &'static str,
    region: &'static str,
    /// The name-search URL; `{name}` is the encoded search name.
    template: &'static str,
    /// The exact-printing page (`productPage`): its `{id}` template and the id that fills it.
    product_page: Option<(&'static str, StoreId)>,
}

/// The mirrored stores, in the SPA's order (`MTG_SECTIONS`).
const MTG_STORES: [Store; 4] = [
    Store {
        name: "TCGplayer",
        region: "Global",
        template: "https://www.tcgplayer.com/search/magic/product?productLineName=magic&view=grid&q={name}",
        product_page: Some(("https://www.tcgplayer.com/product/{id}", StoreId::Tcgplayer)),
    },
    Store {
        name: "Card Kingdom",
        region: "Global",
        template: "https://www.cardkingdom.com/catalog/search?search=header&filter%5Bname%5D={name}",
        product_page: None,
    },
    Store {
        name: "Cardmarket",
        region: "Global",
        template: "https://www.cardmarket.com/en/Magic/Products/Search?searchString={name}",
        product_page: Some((
            "https://www.cardmarket.com/en/Magic/Products?idProduct={id}",
            StoreId::Cardmarket,
        )),
    },
    Store {
        name: "MTG Mate",
        region: "Australia",
        template: "https://www.mtgmate.com.au/cards/search?q={name}",
        product_page: None,
    },
];

/// `buyLinks.ts`' `COMBINED_NAME_LAYOUTS`: layouts catalogued under the combined "A // B".
const COMBINED_NAME_LAYOUTS: [&str; 1] = ["split"];

/// The ids off the detail.
pub fn store_ids(detail: &CardDetailResponse) -> StoreIds {
    StoreIds {
        tcgplayer_id: detail.tcgplayer_id,
        tcgplayer_etched_id: detail.tcgplayer_etched_id,
        cardmarket_id: detail.cardmarket_id,
        multiverse_ids: detail.multiverse_ids.clone(),
        mtgo_id: detail.mtgo_id,
        mtgo_foil_id: detail.mtgo_foil_id,
        arena_id: detail.arena_id,
    }
}

/// `searchName`: a split card keeps its combined name; any other multi-faced card searches
/// by its front face (the first face's name, else the combined name cut at ` // `).
fn search_name(detail: &CardDetailResponse) -> &str {
    let card = &detail.card;
    if card
        .layout
        .as_deref()
        .is_some_and(|layout| COMBINED_NAME_LAYOUTS.contains(&layout))
    {
        return &card.name;
    }
    match card.faces.first().and_then(|face| face.name.as_deref()) {
        Some(front) => front,
        None => card.name.split(" // ").next().unwrap_or(&card.name),
    }
}

/// `buyLinksFor(game, card)` for the mirrored stores: the exact printing's page where the
/// card carries the store's id, else the name search. An unknown game has none.
pub fn buy_links(game: &str, detail: &CardDetailResponse) -> Vec<BuyLink> {
    if game != "mtg" {
        return Vec::new();
    }
    let name = encode_uri_component(search_name(detail));
    MTG_STORES
        .iter()
        .map(|store| {
            let id = store.product_page.and_then(|(template, which)| {
                let id = match which {
                    StoreId::Tcgplayer => detail.tcgplayer_id,
                    StoreId::Cardmarket => detail.cardmarket_id,
                }?;
                Some(template.replace("{id}", &id.to_string()))
            });
            BuyLink {
                store: store.name,
                region: store.region,
                exact_printing: id.is_some(),
                url: id.unwrap_or_else(|| store.template.replace("{name}", &name)),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entities::card;

    fn detail(name: &str, layout: Option<&str>, faces: &[&str]) -> CardDetailResponse {
        let faces = (!faces.is_empty()).then(|| {
            serde_json::to_string(
                &faces
                    .iter()
                    .map(|face| serde_json::json!({ "name": face }))
                    .collect::<Vec<_>>(),
            )
            .unwrap()
        });
        CardDetailResponse::from(card::Model {
            name: name.to_string(),
            layout: layout.map(str::to_string),
            card_faces: faces,
            ..crate::test_support::card_model(1)
        })
    }

    fn url_of<'a>(links: &'a [BuyLink], store: &str) -> &'a BuyLink {
        links.iter().find(|link| link.store == store).expect(store)
    }

    #[test]
    fn a_held_id_links_the_exact_printing_else_the_name_search() {
        let mut card = detail("Sol Ring", None, &[]);
        card.tcgplayer_id = Some(1234);
        card.cardmarket_id = None;
        let links = buy_links("mtg", &card);
        assert_eq!(
            links.iter().map(|l| l.store).collect::<Vec<_>>(),
            ["TCGplayer", "Card Kingdom", "Cardmarket", "MTG Mate"]
        );
        let tcg = url_of(&links, "TCGplayer");
        assert_eq!(tcg.url, "https://www.tcgplayer.com/product/1234");
        assert!(tcg.exact_printing);
        // No Cardmarket id: its name search (the SPA's fallback), never a dead link.
        let cm = url_of(&links, "Cardmarket");
        assert_eq!(
            cm.url,
            "https://www.cardmarket.com/en/Magic/Products/Search?searchString=Sol%20Ring"
        );
        assert!(!cm.exact_printing);
        card.cardmarket_id = Some(99);
        assert_eq!(
            url_of(&buy_links("mtg", &card), "Cardmarket").url,
            "https://www.cardmarket.com/en/Magic/Products?idProduct=99"
        );
        assert_eq!(
            url_of(&links, "MTG Mate").url,
            "https://www.mtgmate.com.au/cards/search?q=Sol%20Ring"
        );
        assert_eq!(url_of(&links, "MTG Mate").region, "Australia");
        assert!(buy_links("pokemon", &card).is_empty());
    }

    /// `searchName` and `encodeURIComponent`, as `buyLinks.spec.ts` pins them.
    #[test]
    fn the_search_name_is_the_spas() {
        let split = detail("Fire // Ice", Some("split"), &["Fire", "Ice"]);
        assert_eq!(search_name(&split), "Fire // Ice");
        let dfc = detail(
            "Delver of Secrets // Insectile Aberration",
            Some("transform"),
            &["Delver of Secrets", "Insectile Aberration"],
        );
        assert_eq!(search_name(&dfc), "Delver of Secrets");
        let faceless = detail("Front // Back", Some("modal_dfc"), &[]);
        assert_eq!(search_name(&faceless), "Front");
        let kingdom = url_of(&buy_links("mtg", &split), "Card Kingdom")
            .url
            .clone();
        assert_eq!(
            kingdom,
            "https://www.cardkingdom.com/catalog/search?search=header&filter%5Bname%5D=Fire%20%2F%2F%20Ice"
        );
        let aether = detail("Æther Vial", None, &[]);
        assert!(
            url_of(&buy_links("mtg", &aether), "TCGplayer")
                .url
                .ends_with("&q=%C3%86ther%20Vial")
        );
    }
}
