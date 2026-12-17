//! Rust port of `web/src/lib/pageMeta.ts`: one function per covered page, from the page's
//! wire data to its resolved head metadata ([`PageMeta`]).
//!
//! A transliteration, kept in step with the TypeScript by the shared golden fixture
//! (`super::golden_tests`). Wording changes start there, not here.

use serde_json::Value;

use super::structured::{
    Crumb, absolute_url, breadcrumb_list, card_crumbs, card_meta_description, card_product_node,
    defined_term_node, defined_term_set_node, glossary_path, graph, keyword_crumbs,
    keyword_meta_description, keyword_path, precon_crumbs, product_meta_description, sealed_crumbs,
    sealed_product_node,
};
use super::text::{clip_text, encode_uri_component, strip_mana_braces};
use super::wire::{
    MetaCard, MetaComponent, MetaKeyword, MetaPrecon, MetaProduct, MetaRuleEntry, MetaRuleLookup,
};

/// The site name: the document-title suffix and `og:site_name` (`SITE_NAME` in `lib/seo.ts`).
pub(crate) const SITE_NAME: &str = "TCGLense";

/// The fallback description (`SITE_DESCRIPTION` in `lib/seo.ts`).
pub(crate) const SITE_DESCRIPTION: &str = "Track trading-card prices over time, catalogue your \
     collection and wish list, and use ghost mode to see exactly which cards you're missing.";

/// The default preview banner (`DEFAULT_OG_IMAGE` in `lib/seo.ts`).
pub(crate) const DEFAULT_OG_IMAGE: &str = "/og-image.png";

/// One page's head metadata — `PageMeta` in `lib/pageMeta.ts`. `None` = the site default.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct PageMeta {
    pub title: Option<String>,
    pub description: Option<String>,
    pub canonical_path: Option<String>,
    pub image: Option<String>,
    pub og_type: Option<String>,
    pub noindex: bool,
    pub json_ld: Option<Value>,
}

impl PageMeta {
    /// The `<title>`: `X · TCGLense`, or the bare site name.
    pub(crate) fn document_title(&self) -> String {
        match self.title.as_deref().filter(|t| !t.is_empty()) {
            Some(title) => format!("{title} · {SITE_NAME}"),
            None => SITE_NAME.to_string(),
        }
    }

    /// The fixture's shape of this meta (camelCase keys, absent = no key), for the golden test.
    #[cfg(test)]
    pub(crate) fn golden_value(&self) -> Value {
        use serde_json::json;
        let mut map = serde_json::Map::new();
        let mut put = |key: &str, value: &Option<String>| {
            if let Some(v) = value {
                map.insert(key.to_string(), json!(v));
            }
        };
        put("title", &self.title);
        put("description", &self.description);
        put("canonicalPath", &self.canonical_path);
        put("image", &self.image);
        put("type", &self.og_type);
        map.insert("noindex".into(), json!(self.noindex));
        if let Some(ld) = &self.json_ld {
            map.insert("jsonLd".into(), ld.clone());
        }
        map.insert("documentTitle".into(), json!(self.document_title()));
        Value::Object(map)
    }
}

/// `productTypeLabel` (`lib/productType.ts`): the readable label for a product-type slug, a
/// humanised fallback for one the table doesn't know. Pinned to the TypeScript table by
/// `product_type_labels_mirror_the_spa`.
pub(crate) fn product_type_label(slug: &str) -> String {
    let known = PRODUCT_TYPE_LABELS
        .iter()
        .find(|(key, _)| *key == slug)
        .map(|(_, label)| (*label).to_string());
    known.unwrap_or_else(|| {
        slug.split('_')
            .filter(|w| !w.is_empty())
            .map(super::text::capitalize)
            .collect::<Vec<_>>()
            .join(" ")
    })
}

pub(crate) const PRODUCT_TYPE_LABELS: &[(&str, &str)] = &[
    ("collector_display", "Collector Booster Box"),
    ("collector_pack", "Collector Booster Pack"),
    ("play_display", "Play Booster Box"),
    ("play_pack", "Play Booster Pack"),
    ("set_display", "Set Booster Box"),
    ("set_pack", "Set Booster Pack"),
    ("draft_display", "Draft Booster Box"),
    ("draft_pack", "Draft Booster Pack"),
    ("prerelease", "Prerelease Pack"),
    ("commander_deck", "Commander Deck"),
    ("secret_lair", "Secret Lair"),
    ("bundle", "Bundle"),
    ("case", "Case"),
    ("starter", "Starter"),
    ("display", "Booster Box"),
    ("pack", "Booster Pack"),
    ("other", "Other"),
];

/// `cardImageUrl(game, id, 'normal')` / `productImageUrl(…)` with `API_URL` = same origin.
fn image_path(game: &str, kind: &str, id: &str) -> String {
    format!(
        "/api/games/{}/{kind}/{}/image?size=normal",
        encode_uri_component(game),
        encode_uri_component(id)
    )
}

// ---------- Home ----------

pub(crate) const HOME_DESCRIPTION: &str = "Browse every set, card, sealed product, and \
     preconstructed deck, chart daily prices, build and analyse decks, and track your \
     collection and wish list.";

pub(crate) fn home() -> PageMeta {
    PageMeta {
        description: Some(HOME_DESCRIPTION.into()),
        canonical_path: Some("/".into()),
        ..PageMeta::default()
    }
}

// ---------- Cards ----------

pub(crate) fn card(origin: &str, game: &str, card: &MetaCard) -> PageMeta {
    let image = card
        .has_image
        .then(|| absolute_url(origin, &image_path(game, "cards", &card.id)))
        .flatten();
    PageMeta {
        title: Some(format!("{} · {}", card.name, card.set_name)),
        description: Some(card_meta_description(card)),
        canonical_path: Some(format!("/cards/{game}/cards/{}", card.id)),
        og_type: Some("product".into()),
        json_ld: graph(vec![
            card_product_node(origin, game, card, image.as_deref()),
            Some(breadcrumb_list(origin, &card_crumbs(game, card))),
        ]),
        image,
        noindex: false,
    }
}

pub(crate) fn set(game: &str, code: &str, set_name: &str) -> PageMeta {
    PageMeta {
        title: Some(set_name.to_string()),
        description: Some(format!(
            "Browse cards from {set_name} on TCGLense, with singles prices tracked over time."
        )),
        canonical_path: Some(format!("/cards/{game}/sets/{code}")),
        ..PageMeta::default()
    }
}

// ---------- Sealed ----------

pub(crate) fn sealed_product(
    origin: &str,
    game: &str,
    product: &MetaProduct,
    components: &[MetaComponent],
) -> PageMeta {
    let type_label = product_type_label(&product.product_type);
    let set_name = product
        .set_name
        .clone()
        .unwrap_or_else(|| product.set_code.to_uppercase());
    let image = product
        .has_image
        .then(|| absolute_url(origin, &image_path(game, "products", &product.id)))
        .flatten();
    PageMeta {
        title: Some(product.name.clone()),
        description: Some(product_meta_description(
            product,
            &type_label,
            &set_name,
            components,
        )),
        canonical_path: Some(format!("/sealed/{game}/{}", product.id)),
        og_type: Some("product".into()),
        json_ld: graph(vec![
            sealed_product_node(
                origin,
                game,
                product,
                &type_label,
                &set_name,
                components,
                image.as_deref(),
            ),
            Some(breadcrumb_list(origin, &sealed_crumbs(game, product))),
        ]),
        image,
        noindex: false,
    }
}

/// The set-scoped sealed browse (`code` given). `set_name` is the resolved display name.
pub(crate) fn sealed_set(game: &str, game_name: &str, code: &str, set_name: &str) -> PageMeta {
    PageMeta {
        title: Some(format!("{set_name} sealed products — {game_name}")),
        description: Some(format!(
            "Browse sealed {game_name} products from {set_name} — booster boxes, bundles and \
             decks — with current prices and price history on TCGLense."
        )),
        canonical_path: Some(format!("/sealed/{game}/sets/{code}")),
        ..PageMeta::default()
    }
}

// ---------- Precons ----------

pub(crate) fn precon(origin: &str, game: &str, game_name: &str, precon: &MetaPrecon) -> PageMeta {
    let set_label = precon
        .set_name
        .clone()
        .unwrap_or_else(|| precon.set_code.to_uppercase());
    PageMeta {
        title: Some(format!(
            "{} — {} · {set_label}",
            precon.name, precon.deck_type
        )),
        description: Some(format!(
            "The full decklist for {}, the {} from {set_label} — {} cards, with prices, on \
             TCGLense.",
            precon.name, precon.deck_type, precon.card_count
        )),
        canonical_path: Some(format!("/decks/{game}/precons/{}", precon.slug)),
        json_ld: graph(vec![
            Some(breadcrumb_list(
                origin,
                &precon_crumbs(game, game_name, &precon.name),
            )),
            precon.product.as_ref().and_then(|product| {
                sealed_product_node(
                    origin,
                    game,
                    product,
                    &product_type_label(&product.product_type),
                    &set_label,
                    &[],
                    None,
                )
            }),
        ]),
        ..PageMeta::default()
    }
}

// ---------- Keyword glossary ----------

pub(crate) fn keyword_hub() -> PageMeta {
    PageMeta {
        title: Some("Trading card game keyword glossaries".into()),
        description: Some(
            "Look up what any trading-card keyword does — every keyword ability, keyword action \
             and ability word explained, with the cards that use it."
                .into(),
        ),
        canonical_path: Some("/keywords".into()),
        ..PageMeta::default()
    }
}

pub(crate) fn keyword_index(origin: &str, game: &str, game_name: &str) -> PageMeta {
    PageMeta {
        title: Some(format!("{game_name} keyword glossary")),
        description: Some(format!(
            "Every {game_name} keyword ability, keyword action and ability word explained — \
             look up what each one does and see the cards that use it."
        )),
        canonical_path: Some(glossary_path(game)),
        json_ld: graph(vec![Some(defined_term_set_node(origin, game, game_name))]),
        ..PageMeta::default()
    }
}

/// `KIND_LABELS` (`lib/keywords.ts`), lower-cased as the title uses it.
fn kind_label_lower(kind: &str) -> String {
    match kind {
        "ability" => "keyword ability".into(),
        "action" => "keyword action".into(),
        "ability_word" => "ability word".into(),
        other => other.to_lowercase(),
    }
}

pub(crate) fn keyword(origin: &str, game: &str, game_name: &str, entry: &MetaKeyword) -> PageMeta {
    PageMeta {
        title: Some(format!(
            "{} — {game_name} {}",
            entry.name,
            kind_label_lower(&entry.kind)
        )),
        description: Some(keyword_meta_description(entry)),
        canonical_path: Some(keyword_path(game, &entry.slug)),
        json_ld: graph(vec![
            Some(defined_term_node(origin, game, game_name, entry)),
            Some(breadcrumb_list(origin, &keyword_crumbs(game, &entry.name))),
        ]),
        ..PageMeta::default()
    }
}

// ---------- Comprehensive Rules ----------

pub(crate) fn rules_hub() -> PageMeta {
    PageMeta {
        title: Some("Trading card game Comprehensive Rules".into()),
        description: Some(
            "Browse and search the Comprehensive Rules of trading card games — every section, \
             rule and subrule, with the glossary, linked by number."
                .into(),
        ),
        canonical_path: Some("/rules".into()),
        ..PageMeta::default()
    }
}

/// `rulesPath`.
pub(crate) fn rules_path(game: &str) -> String {
    format!("/rules/{}", encode_uri_component(game))
}

/// `rulePath`.
pub(crate) fn rule_path(game: &str, number: &str) -> String {
    format!("{}/{number}", rules_path(game))
}

/// A game's rules contents, unsearched (a `?q=` view is left to the client — see `load`).
pub(crate) fn rules(game: &str, game_name: &str) -> PageMeta {
    PageMeta {
        title: Some(format!("{game_name} Comprehensive Rules")),
        description: Some(format!(
            "Browse and search the {game_name} Comprehensive Rules — every section, rule and \
             subrule plus the glossary, linked by number. Unofficial; the official document \
             governs."
        )),
        canonical_path: Some(rules_path(game)),
        ..PageMeta::default()
    }
}

/// `ruleShortText` / `ruleLabel` (`lib/rules.ts`).
pub(crate) fn rule_label(entry: &MetaRuleEntry, max: usize) -> String {
    let short = if entry.heading {
        entry.text.clone()
    } else {
        clip_text(&entry.text, max)
    };
    format!("{} {short}", entry.number)
}

/// `ruleMetaDescription`.
fn rule_meta_description(
    entry: &MetaRuleEntry,
    source_name: &str,
    first_child: Option<&MetaRuleEntry>,
) -> String {
    let body = if entry.heading {
        let child = first_child
            .map(|c| format!(" {} {}", c.number, c.text))
            .unwrap_or_default();
        format!("{source_name} {}, {}.{child}", entry.number, entry.text)
    } else {
        format!("{} {}", entry.number, entry.text)
    };
    clip_text(
        &strip_mana_braces(&body),
        super::structured::MAX_DESCRIPTION,
    )
}

/// `ruleCrumbs`.
fn rule_crumbs(game: &str, ancestors: &[MetaRuleEntry], entry: &MetaRuleEntry) -> Vec<Crumb> {
    let mut crumbs = vec![
        Crumb::link("Home", "/"),
        Crumb::link("Rules", rules_path(game)),
    ];
    crumbs.extend(
        ancestors
            .iter()
            .map(|a| Crumb::link(rule_label(a, 32), rule_path(game, &a.number))),
    );
    crumbs.push(Crumb::here(rule_label(entry, 32)));
    crumbs
}

pub(crate) fn rule(origin: &str, game: &str, lookup: &MetaRuleLookup) -> PageMeta {
    let rule = &lookup.rule;
    PageMeta {
        title: Some(format!("{} — Comprehensive Rules", rule_label(rule, 48))),
        description: Some(rule_meta_description(
            rule,
            &lookup.source.name,
            lookup.children.first(),
        )),
        canonical_path: Some(rule_path(game, &rule.number)),
        json_ld: graph(vec![Some(breadcrumb_list(
            origin,
            &rule_crumbs(game, &lookup.ancestors, rule),
        ))]),
        ..PageMeta::default()
    }
}

// ---------- Release calendar ----------

pub(crate) fn releases_hub() -> PageMeta {
    PageMeta {
        title: Some("Release calendar".into()),
        description: Some(
            "Upcoming and recent trading-card game releases by month — sets, Secret Lair drops, \
             preconstructed decks and sealed products — with release dates and a day-before \
             heads-up."
                .into(),
        ),
        canonical_path: Some("/releases".into()),
        ..PageMeta::default()
    }
}

pub(crate) fn releases(game: &str, game_name: &str) -> PageMeta {
    PageMeta {
        title: Some(format!("{game_name} release calendar")),
        description: Some(format!(
            "Upcoming and recent {game_name} releases by month — sets, Secret Lair drops, \
             preconstructed decks and sealed products, with release dates from the catalog and \
             a day-before heads-up on TCGLense."
        )),
        canonical_path: Some(format!("/releases/{}", encode_uri_component(game))),
        ..PageMeta::default()
    }
}

// ---------- Precon catalog stats ----------

/// The stats hub's `precons` page — titled like its shell-only siblings (`useStatsSubpage`).
pub(crate) fn precon_stats(game: &str, game_name: &str) -> PageMeta {
    PageMeta {
        title: Some(format!("Preconstructed decks · {game_name} statistics")),
        description: Some(format!(
            "Stats across every {game_name} preconstructed deck — the cards printed in the most \
             precons, decks released per year by type, colour-identity coverage, and estimated \
             value against MSRP, on TCGLense."
        )),
        canonical_path: Some(format!("/stats/{}/precons", encode_uri_component(game))),
        ..PageMeta::default()
    }
}

// ---------- Commander landscape ----------

/// The stats hub's `commander` page — titled like its shell-only siblings (`useStatsSubpage`).
pub(crate) fn commander_stats(game: &str, game_name: &str) -> PageMeta {
    PageMeta {
        title: Some(format!("Commander landscape · {game_name} statistics")),
        description: Some(format!(
            "How many {game_name} cards can lead a Commander deck in each of the 32 colour \
             identities and how that has grown by year — with the most popular commanders, \
             the combo database by colour and bracket, and the Game Changers list."
        )),
        canonical_path: Some(format!("/stats/{}/commander", encode_uri_component(game))),
        ..PageMeta::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The TypeScript table is the source of truth for the labels; this reads it and fails when
    /// the two differ, so a new product type can't render one label in the browser and another
    /// in the server-rendered head.
    #[test]
    fn product_type_labels_mirror_the_spa() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../web/src/lib/productType.ts");
        let source = std::fs::read_to_string(path).expect("read web/src/lib/productType.ts");
        let start = source
            .find("const PRODUCT_TYPE_LABELS")
            .expect("PRODUCT_TYPE_LABELS in productType.ts");
        let block = &source[start..];
        let block = &block[..block.find('}').expect("end of the label table")];
        let re = regex::Regex::new(r"(\w+):\s*'([^']*)'").expect("label regex");
        let parsed: Vec<(String, String)> = re
            .captures_iter(block)
            .map(|c| (c[1].to_string(), c[2].to_string()))
            .collect();
        let ours: Vec<(String, String)> = PRODUCT_TYPE_LABELS
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        assert_eq!(
            parsed, ours,
            "PRODUCT_TYPE_LABELS drifted from productType.ts"
        );
        assert_eq!(product_type_label("mystery_thing_box"), "Mystery Thing Box");
        assert_eq!(product_type_label("__"), "");
    }
}
