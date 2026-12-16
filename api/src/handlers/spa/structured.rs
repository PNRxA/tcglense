//! Rust port of `web/src/lib/structuredData.ts`: the meta-description assembly and the
//! schema.org JSON-LD nodes (card / sealed `Product`, `BreadcrumbList`, `DefinedTerm`).
//!
//! Every function here is a transliteration of its TypeScript namesake and must stay one —
//! the rationale for each rule (why a `Product` needs `offers`, why contents are `isRelatedTo`,
//! why the keyword snippet leads with the definition) lives in that file's comments, not
//! here. The shared golden fixture pins the two together (`super::golden_tests`).

use serde_json::{Map, Value, json};

use super::text::{
    capitalize, collapse_ws, en_us_dollars, js_last_space, js_len, js_number, js_slice_to, js_trim,
    strip_cost_braces, strip_mana_braces, to_fixed_2,
};
use super::wire::{MetaCard, MetaComponent, MetaKeyword, MetaProduct};

/// Fixed call-to-action closing every card / sealed meta description.
const TRACKING_TAIL: &str = "Track its price history on TCGLense.";
/// Meta-description length target (UTF-16 units, as `.length` counts).
pub(crate) const MAX_DESCRIPTION: usize = 160;
/// JSON-LD `description` cap.
const MAX_JSON_LD_DESCRIPTION: usize = 500;

/// Absolute URL for a root-relative path (`absoluteUrl` in `lib/seo.ts`), against the
/// configured public site origin — never the request's `Host`.
pub(crate) fn absolute_url(origin: &str, path_or_url: &str) -> Option<String> {
    if path_or_url.is_empty() {
        return None;
    }
    let lower = path_or_url
        .get(..8)
        .unwrap_or(path_or_url)
        .to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Some(path_or_url.to_string());
    }
    Some(if path_or_url.starts_with('/') {
        format!("{origin}{path_or_url}")
    } else {
        format!("{origin}/{path_or_url}")
    })
}

/// `formatUsd`'s en-US twin (`seoUsd`): `$1,234.56`, `$<raw>` when unparseable.
fn seo_usd(raw: Option<&str>) -> Option<String> {
    let raw = raw.filter(|r| !r.is_empty())?;
    Some(match js_number(raw) {
        Some(n) if n.is_finite() => en_us_dollars(n),
        _ => format!("${raw}"),
    })
}

/// A JavaScript number as JSON: an integral value serialises without a fraction, as
/// `JSON.stringify` writes it.
fn js_number_value(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < 9_007_199_254_740_992.0 {
        json!(n as i64)
    } else {
        json!(n)
    }
}

/// `assembleMetaDescription`: the lead plus the longest prefix of `clauses` that fits with the
/// tail; stops at the first clause that doesn't (an absent clause is skipped, not a stop).
pub(crate) fn assemble_meta_description(lead: &str, clauses: &[Option<String>]) -> String {
    let mut out = lead.to_string();
    for clause in clauses.iter().flatten() {
        if clause.is_empty() {
            continue;
        }
        if js_len(&format!("{out} {clause} {TRACKING_TAIL}")) > MAX_DESCRIPTION {
            break;
        }
        out.push(' ');
        out.push_str(clause);
    }
    js_trim(&collapse_ws(&format!("{out} {TRACKING_TAIL}"))).to_string()
}

/// `prop(name, value)` — a `PropertyValue`, or `None` for an absent/empty value.
fn prop(name: &str, value: Option<Value>) -> Option<Value> {
    match value {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if s.is_empty() => None,
        Some(v) => Some(json!({ "@type": "PropertyValue", "name": name, "value": v })),
    }
}

fn str_value(s: Option<&str>) -> Option<Value> {
    s.map(|s| Value::String(s.to_string()))
}

/// `manaCostPlain`.
fn mana_cost_plain(cost: Option<&str>) -> Option<String> {
    let cost = cost.filter(|c| !c.is_empty())?;
    let stripped = strip_cost_braces(cost);
    (!stripped.is_empty()).then_some(stripped)
}

/// `colorNames`.
fn color_names(letters: &[String]) -> Option<String> {
    if letters.is_empty() {
        return None;
    }
    Some(
        letters
            .iter()
            .map(|l| match l.as_str() {
                "W" => "White",
                "U" => "Blue",
                "B" => "Black",
                "R" => "Red",
                "G" => "Green",
                "C" => "Colorless",
                other => other,
            })
            .collect::<Vec<_>>()
            .join("/"),
    )
}

/// `priceNumber`: a positive finite number, else `None`.
fn price_number(raw: Option<&str>) -> Option<f64> {
    let raw = raw.filter(|r| !r.is_empty())?;
    js_number(raw).filter(|n| n.is_finite() && *n > 0.0)
}

/// `marketOffers`: one distinct price → `Offer`, several → `AggregateOffer`, none → `None`.
pub(crate) fn market_offers(
    prices: &[Option<&str>],
    currency: &str,
    url: Option<&str>,
) -> Option<Map<String, Value>> {
    // `[...new Set(numbers)]` — dedupe by value, keeping first-seen order.
    let mut values: Vec<f64> = Vec::new();
    for n in prices.iter().filter_map(|p| price_number(*p)) {
        if !values.contains(&n) {
            values.push(n);
        }
    }
    if values.is_empty() {
        return None;
    }
    let min = values.iter().copied().fold(f64::INFINITY, f64::min);
    let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let mut node = Map::new();
    if values.len() == 1 {
        node.insert("@type".into(), json!("Offer"));
        node.insert("price".into(), json!(to_fixed_2(min)));
        node.insert("priceCurrency".into(), json!(currency));
    } else {
        node.insert("@type".into(), json!("AggregateOffer"));
        node.insert("lowPrice".into(), json!(to_fixed_2(min)));
        node.insert("highPrice".into(), json!(to_fixed_2(max)));
        node.insert("offerCount".into(), json!(values.len()));
        node.insert("priceCurrency".into(), json!(currency));
    }
    if let Some(url) = url.filter(|u| !u.is_empty()) {
        node.insert("url".into(), json!(url));
    }
    Some(node)
}

/// `/^\d{4}-\d{2}-\d{2}/` then `.slice(0, 10)`.
fn release_date(raw: Option<&str>) -> Option<String> {
    let raw = raw?;
    let b = raw.as_bytes();
    let shaped = b.len() >= 10
        && b[..4].iter().all(u8::is_ascii_digit)
        && b[4] == b'-'
        && b[5..7].iter().all(u8::is_ascii_digit)
        && b[7] == b'-'
        && b[8..10].iter().all(u8::is_ascii_digit);
    shaped.then(|| raw[..10].to_string())
}

// ---------- Card ----------

/// `cardMetaDescription`.
pub(crate) fn card_meta_description(c: &MetaCard) -> String {
    let descriptor = [
        c.rarity
            .as_deref()
            .filter(|r| !r.is_empty())
            .map(capitalize),
        c.type_line.clone(),
    ]
    .into_iter()
    .flatten()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(" ");
    let provenance = [c.set_name.clone(), format!("#{}", c.collector_number)]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let middle = [Some(descriptor).filter(|d| !d.is_empty()), Some(provenance)]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let lead = format!("{} — {middle}.", c.name);
    let usd = seo_usd(c.prices.usd.as_deref());
    assemble_meta_description(&lead, &[usd.map(|u| format!("Latest price {u}."))])
}

/// `cardJsonLdDescription`.
fn card_json_ld_description(c: &MetaCard) -> String {
    let descriptor = [
        c.rarity
            .as_deref()
            .filter(|r| !r.is_empty())
            .map(capitalize),
        c.type_line.clone(),
        (!c.set_name.is_empty()).then(|| format!("from {}", c.set_name)),
    ]
    .into_iter()
    .flatten()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(" ");
    let oracle = if c.faces.is_empty() {
        c.oracle_text.clone().unwrap_or_default()
    } else {
        c.faces
            .iter()
            .filter_map(|f| f.oracle_text.clone())
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join(" // ")
    };
    let body = if oracle.is_empty() {
        String::new()
    } else {
        strip_mana_braces(&oracle)
    };
    let head = if descriptor.is_empty() {
        format!("{}.", c.name)
    } else {
        format!("{} — {descriptor}.", c.name)
    };
    let joined = [head, body]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    js_slice_to(&joined, MAX_JSON_LD_DESCRIPTION)
}

/// `cardOffers`: USD (regular + foil + etched), else EUR; never MTGO tix.
fn card_offers(origin: &str, game: &str, c: &MetaCard) -> Option<Map<String, Value>> {
    let url = absolute_url(origin, &format!("/cards/{game}/cards/{}", c.id));
    market_offers(
        &[
            c.prices.usd.as_deref(),
            c.prices.usd_foil.as_deref(),
            c.prices.usd_etched.as_deref(),
        ],
        "USD",
        url.as_deref(),
    )
    .or_else(|| market_offers(&[c.prices.eur.as_deref()], "EUR", url.as_deref()))
}

/// `cardProductNode`: the card's `Product`, or `None` when it has no tracked price.
pub(crate) fn card_product_node(
    origin: &str,
    game: &str,
    c: &MetaCard,
    image: Option<&str>,
) -> Option<Value> {
    let offers = card_offers(origin, game, c)?;
    let props: Vec<Value> = [
        prop("Set", str_value(Some(&c.set_name))),
        prop("Set code", str_value(Some(&c.set_code.to_uppercase()))),
        prop("Collector number", str_value(Some(&c.collector_number))),
        prop(
            "Rarity",
            c.rarity
                .as_deref()
                .filter(|r| !r.is_empty())
                .map(|r| Value::String(capitalize(r))),
        ),
        prop(
            "Mana cost",
            mana_cost_plain(c.mana_cost.as_deref()).map(Value::String),
        ),
        prop("Mana value", c.cmc.map(js_number_value)),
        prop(
            "Color identity",
            color_names(&c.color_identity).map(Value::String),
        ),
        prop("Power", str_value(c.power.as_deref())),
        prop("Toughness", str_value(c.toughness.as_deref())),
        prop("Loyalty", str_value(c.loyalty.as_deref())),
        if !c.lang.is_empty() && c.lang != "en" {
            prop("Language", str_value(Some(&c.lang)))
        } else {
            None
        },
    ]
    .into_iter()
    .flatten()
    .collect();

    let mut node = Map::new();
    node.insert("@type".into(), json!("Product"));
    node.insert("name".into(), json!(c.name));
    node.insert(
        "brand".into(),
        json!({ "@type": "Brand", "name": c.set_name }),
    );
    node.insert("description".into(), json!(card_json_ld_description(c)));
    node.insert(
        "sku".into(),
        json!(format!(
            "{}-{}",
            c.set_code.to_uppercase(),
            c.collector_number
        )),
    );
    node.insert("offers".into(), Value::Object(offers));
    node.insert("additionalProperty".into(), Value::Array(props));
    if let Some(image) = image.filter(|i| !i.is_empty()) {
        node.insert("image".into(), json!(image));
    }
    if let Some(type_line) = c.type_line.as_deref().filter(|t| !t.is_empty()) {
        node.insert("category".into(), json!(type_line));
    }
    if let Some(date) = release_date(c.released_at.as_deref()) {
        node.insert("releaseDate".into(), json!(date));
    }
    Some(Value::Object(node))
}

// ---------- Sealed product ----------

/// `contentsSummary`.
pub(crate) fn contents_summary(components: &[MetaComponent]) -> Option<String> {
    let items: Vec<&MetaComponent> = components
        .iter()
        .filter(|c| !c.name.is_empty() && c.quantity >= 1)
        .collect();
    if items.is_empty() {
        return None;
    }
    let shown: Vec<String> = items
        .iter()
        .take(2)
        .map(|c| format!("{}× {}", c.quantity, c.name))
        .collect();
    Some(format!(
        "Contains {}{}.",
        shown.join(", "),
        if items.len() > 2 { " and more" } else { "" }
    ))
}

/// `productMetaDescription`.
pub(crate) fn product_meta_description(
    p: &MetaProduct,
    type_label: &str,
    set_name: &str,
    components: &[MetaComponent],
) -> String {
    let name_lc = p.name.to_lowercase();
    let context = [type_label, set_name]
        .into_iter()
        .filter(|t| !t.is_empty() && !name_lc.contains(&t.to_lowercase()))
        .collect::<Vec<_>>()
        .join(" · ");
    let lead = if context.is_empty() {
        format!("{}.", p.name)
    } else {
        format!("{} — {context}.", p.name)
    };
    let usd = seo_usd(p.prices.usd.as_deref());
    assemble_meta_description(
        &lead,
        &[
            contents_summary(components),
            usd.map(|u| format!("Latest price {u}.")),
        ],
    )
}

/// `productJsonLdDescription`.
fn product_json_ld_description(
    p: &MetaProduct,
    type_label: &str,
    set_name: &str,
    components: &[MetaComponent],
) -> String {
    let from = if set_name.is_empty() {
        String::new()
    } else {
        format!(" from {set_name}")
    };
    let lead = format!("{} is a {type_label}{from}.", p.name);
    let items: Vec<&MetaComponent> = components.iter().filter(|c| !c.name.is_empty()).collect();
    if items.is_empty() {
        return js_slice_to(&lead, MAX_JSON_LD_DESCRIPTION);
    }
    let all = items
        .iter()
        .map(|c| format!("{}× {}", c.quantity, c.name))
        .collect::<Vec<_>>()
        .join(", ");
    js_slice_to(&format!("{lead} Contents: {all}."), MAX_JSON_LD_DESCRIPTION)
}

/// `productOffers`: market USD, else the MSRP tagged as such.
fn product_offers(origin: &str, game: &str, p: &MetaProduct) -> Option<Map<String, Value>> {
    let url = p
        .url
        .clone()
        .or_else(|| absolute_url(origin, &format!("/sealed/{game}/{}", p.id)));
    if let Some(market) = market_offers(
        &[p.prices.usd.as_deref(), p.prices.usd_foil.as_deref()],
        "USD",
        url.as_deref(),
    ) {
        return Some(market);
    }
    let mut list = market_offers(&[p.msrp.as_deref()], "USD", url.as_deref())?;
    let price = list.get("price").cloned().unwrap_or(Value::Null);
    list.insert(
        "priceSpecification".into(),
        json!({
            "@type": "UnitPriceSpecification",
            "priceType": "https://schema.org/MSRP",
            "price": price,
            "priceCurrency": "USD",
        }),
    );
    Some(list)
}

/// `sealedProductNode`.
pub(crate) fn sealed_product_node(
    origin: &str,
    game: &str,
    p: &MetaProduct,
    type_label: &str,
    set_name: &str,
    components: &[MetaComponent],
    image: Option<&str>,
) -> Option<Value> {
    let offers = product_offers(origin, game, p)?;
    let props: Vec<Value> = [
        prop("Set", str_value(Some(set_name))),
        prop("Set code", str_value(Some(&p.set_code.to_uppercase()))),
        prop("Product type", str_value(Some(type_label))),
    ]
    .into_iter()
    .flatten()
    .collect();

    let mut node = Map::new();
    node.insert("@type".into(), json!("Product"));
    node.insert("name".into(), json!(p.name));
    node.insert(
        "description".into(),
        json!(product_json_ld_description(
            p, type_label, set_name, components
        )),
    );
    node.insert("sku".into(), json!(p.id));
    node.insert("offers".into(), Value::Object(offers));
    node.insert("additionalProperty".into(), Value::Array(props));
    if !type_label.is_empty() {
        node.insert("category".into(), json!(type_label));
    }
    if !set_name.is_empty() {
        node.insert(
            "brand".into(),
            json!({ "@type": "Brand", "name": set_name }),
        );
    }
    if let Some(image) = image.filter(|i| !i.is_empty()) {
        node.insert("image".into(), json!(image));
    }
    if let Some(date) = release_date(p.released_at.as_deref()) {
        node.insert("releaseDate".into(), json!(date));
    }
    let related: Vec<Value> = components
        .iter()
        .filter_map(|c| {
            if let Some(product) = &c.product {
                Some(json!({
                    "@type": "Product",
                    "name": c.name,
                    "url": absolute_url(origin, &format!("/sealed/{game}/{}", product.id)),
                }))
            } else {
                c.card.as_ref().map(|card| {
                    json!({
                        "@type": "Product",
                        "name": c.name,
                        "url": absolute_url(origin, &format!("/cards/{game}/cards/{}", card.id)),
                    })
                })
            }
        })
        .take(20)
        .collect();
    if !related.is_empty() {
        node.insert("isRelatedTo".into(), Value::Array(related));
    }
    Some(Value::Object(node))
}

// ---------- Breadcrumbs + graph ----------

/// One breadcrumb step (`Crumb`): the terminal crumb has no link.
#[derive(Debug, Clone)]
pub(crate) struct Crumb {
    pub label: String,
    pub to: Option<String>,
}

impl Crumb {
    pub(crate) fn link(label: impl Into<String>, to: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            to: Some(to.into()),
        }
    }

    pub(crate) fn here(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            to: None,
        }
    }
}

/// `breadcrumbList`.
pub(crate) fn breadcrumb_list(origin: &str, crumbs: &[Crumb]) -> Value {
    let items: Vec<Value> = crumbs
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let mut element = Map::new();
            element.insert("@type".into(), json!("ListItem"));
            element.insert("position".into(), json!(i + 1));
            element.insert("name".into(), json!(c.label));
            if let Some(url) = c.to.as_deref().and_then(|to| absolute_url(origin, to)) {
                element.insert("item".into(), json!(url));
            }
            Value::Object(element)
        })
        .collect();
    json!({ "@type": "BreadcrumbList", "itemListElement": items })
}

/// `graph`: one `@graph` over the present nodes, `None` when there are none.
pub(crate) fn graph(nodes: Vec<Option<Value>>) -> Option<Value> {
    let present: Vec<Value> = nodes.into_iter().flatten().collect();
    (!present.is_empty()).then(|| json!({ "@context": "https://schema.org", "@graph": present }))
}

/// `cardCrumbs`.
pub(crate) fn card_crumbs(game: &str, c: &MetaCard) -> Vec<Crumb> {
    vec![
        Crumb::link("Home", "/"),
        Crumb::link("Cards", format!("/cards/{game}/cards")),
        Crumb::link(
            c.set_name.clone(),
            format!("/cards/{game}/sets/{}", c.set_code),
        ),
        Crumb::here(c.name.clone()),
    ]
}

/// `sealedCrumbs`.
pub(crate) fn sealed_crumbs(game: &str, p: &MetaProduct) -> Vec<Crumb> {
    vec![
        Crumb::link("Home", "/"),
        Crumb::link("Sealed", format!("/sealed/{game}")),
        Crumb::here(p.name.clone()),
    ]
}

/// `preconCrumbs`.
pub(crate) fn precon_crumbs(game: &str, game_name: &str, name: &str) -> Vec<Crumb> {
    vec![
        Crumb::link("Home", "/"),
        Crumb::link("Preconstructed", "/precons"),
        Crumb::link(game_name, format!("/decks/{game}/precons")),
        Crumb::here(name),
    ]
}

/// `glossaryPath` (`lib/keywords.ts`).
pub(crate) fn glossary_path(game: &str) -> String {
    format!("/keywords/{}", super::text::encode_uri_component(game))
}

/// `keywordPath` (`lib/keywords.ts`).
pub(crate) fn keyword_path(game: &str, slug: &str) -> String {
    format!("{}/{slug}", glossary_path(game))
}

/// `keywordCrumbs`.
pub(crate) fn keyword_crumbs(game: &str, name: &str) -> Vec<Crumb> {
    vec![
        Crumb::link("Home", "/"),
        Crumb::link("Keywords", glossary_path(game)),
        Crumb::here(name),
    ]
}

/// `keywordMetaDescription`: the definition leads; the tail only when it fits.
pub(crate) fn keyword_meta_description(keyword: &MetaKeyword) -> String {
    let tail = "See the cards that use it, with prices, on TCGLense.";
    let lead = format!("{}: {}", keyword.name, strip_mana_braces(&keyword.text));
    let lead = js_trim(&collapse_ws(&lead)).to_string();
    let with_tail = format!("{lead} {tail}");
    if js_len(&with_tail) <= MAX_DESCRIPTION {
        return with_tail;
    }
    if js_len(&lead) <= MAX_DESCRIPTION {
        return lead;
    }
    let clipped = js_slice_to(&lead, MAX_DESCRIPTION - 1);
    let cut = match js_last_space(&clipped) {
        Some(at) if at > 0 => js_slice_to(&clipped, at),
        _ => clipped,
    };
    let cut = cut
        .strip_suffix([',', ';', ':'])
        .map(str::to_string)
        .unwrap_or(cut);
    format!("{cut}…")
}

/// `definedTermSetNode`.
pub(crate) fn defined_term_set_node(origin: &str, game: &str, game_name: &str) -> Value {
    json!({
        "@type": "DefinedTermSet",
        "name": format!("{game_name} keyword glossary"),
        "url": absolute_url(origin, &glossary_path(game)),
    })
}

/// `definedTermNode`.
pub(crate) fn defined_term_node(
    origin: &str,
    game: &str,
    game_name: &str,
    keyword: &MetaKeyword,
) -> Value {
    json!({
        "@type": "DefinedTerm",
        "name": keyword.name,
        "description": js_slice_to(&strip_mana_braces(&keyword.text), MAX_JSON_LD_DESCRIPTION),
        "url": absolute_url(origin, &keyword_path(game, &keyword.slug)),
        "inDefinedTermSet": defined_term_set_node(origin, game, game_name),
    })
}
