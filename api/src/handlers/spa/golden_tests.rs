//! The Rust half of the page-metadata golden fixture shared with the SPA
//! (`web/src/lib/__tests__/fixtures/page-meta-golden.json`; the client half is
//! `pageMeta.golden.spec.ts`). Each case is a page's wire input and the head metadata both
//! sides must produce; JSON-LD is compared as parsed JSON.
//!
//! The server only renders pages that exist, so the client-only cases — a page whose data is
//! absent or whose game is unknown (a 404, which the API answers with its not-found shell
//! instead) or a rules game with no rulebook — are skipped here; every rendered page kind is
//! covered.

use serde_json::Value;

use super::pages::{self, PageMeta};
use super::wire::{MetaCard, MetaComponent, MetaKeyword, MetaPrecon, MetaProduct, MetaRuleLookup};

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../web/src/lib/__tests__/fixtures/page-meta-golden.json"
);

fn arg<'a>(args: &'a Value, key: &str) -> &'a Value {
    &args[key]
}

fn s<'a>(args: &'a Value, key: &str) -> &'a str {
    args[key].as_str().unwrap_or_default()
}

fn parse<T: serde::de::DeserializeOwned>(value: &Value, case: &str) -> T {
    serde_json::from_value(value.clone()).unwrap_or_else(|e| panic!("{case}: bad input: {e}"))
}

/// The server's meta for one case, or `None` when the server never renders that state.
fn build(page: &str, args: &Value, origin: &str, name: &str) -> Option<PageMeta> {
    let absent = |key: &str| arg(args, key).is_null() || args["notFound"] == Value::Bool(true);
    Some(match page {
        "home" => pages::home(),
        "card" => {
            if absent("card") {
                return None;
            }
            let card: MetaCard = parse(arg(args, "card"), name);
            pages::card(origin, s(args, "game"), &card)
        }
        "set" => {
            if absent("set") {
                return None;
            }
            pages::set(s(args, "game"), s(args, "code"), s(&args["set"], "name"))
        }
        "sealedProduct" => {
            if absent("product") {
                return None;
            }
            let product: MetaProduct = parse(arg(args, "product"), name);
            let components: Vec<MetaComponent> = parse(arg(args, "components"), name);
            pages::sealed_product(origin, s(args, "game"), &product, &components)
        }
        "sealedBrowse" => {
            if args["notFound"] == Value::Bool(true) || args["code"].is_null() {
                return None;
            }
            pages::sealed_set(
                s(args, "game"),
                s(args, "gameName"),
                s(args, "code"),
                s(args, "setName"),
            )
        }
        "precon" => {
            if absent("precon") {
                return None;
            }
            let precon: MetaPrecon = parse(arg(args, "precon"), name);
            pages::precon(origin, s(args, "game"), s(args, "gameName"), &precon)
        }
        "keyword" => {
            if absent("entry") {
                return None;
            }
            let entry: MetaKeyword = parse(arg(args, "entry"), name);
            pages::keyword(origin, s(args, "game"), s(args, "gameName"), &entry)
        }
        "keywordIndex" => {
            if args["notFound"] == Value::Bool(true) {
                return None;
            }
            pages::keyword_index(origin, s(args, "game"), s(args, "gameName"))
        }
        "keywordHub" => pages::keyword_hub(),
        "rules" => {
            if args["missing"] == Value::Bool(true) || !s(args, "search").is_empty() {
                return None;
            }
            pages::rules(s(args, "game"), s(args, "gameName"))
        }
        "rule" => {
            if absent("lookup") {
                return None;
            }
            let lookup: MetaRuleLookup = parse(arg(args, "lookup"), name);
            pages::rule(origin, s(args, "game"), &lookup)
        }
        "rulesHub" => pages::rules_hub(),
        "releases" => {
            if args["notFound"] == Value::Bool(true) {
                return None;
            }
            pages::releases(s(args, "game"), s(args, "gameName"))
        }
        "releasesHub" => pages::releases_hub(),
        "preconStats" => {
            if args["notFound"] == Value::Bool(true) {
                return None;
            }
            pages::precon_stats(s(args, "game"), s(args, "gameName"))
        }
        "commanderStats" => {
            if args["notFound"] == Value::Bool(true) {
                return None;
            }
            pages::commander_stats(s(args, "game"), s(args, "gameName"))
        }
        other => panic!("{name}: unknown golden page kind {other:?}"),
    })
}

#[test]
fn page_meta_matches_the_shared_golden_fixture() {
    let raw = std::fs::read_to_string(FIXTURE).expect("read the shared golden fixture");
    let golden: Value = serde_json::from_str(&raw).expect("fixture is JSON");
    let origin = golden["origin"].as_str().expect("fixture origin");
    let cases = golden["cases"].as_array().expect("fixture cases");

    let mut compared = std::collections::BTreeSet::new();
    let mut failures = Vec::new();
    for case in cases {
        let name = case["name"].as_str().expect("case name");
        let page = case["page"].as_str().expect("case page");
        let Some(meta) = build(page, &case["args"], origin, name) else {
            continue;
        };
        compared.insert(page.to_string());
        let actual = meta.golden_value();
        if actual != case["expected"] {
            failures.push(format!(
                "{name}\n  expected: {}\n  actual:   {}",
                case["expected"], actual
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "server page meta drifted from the client's (fix the Rust port in handlers/spa/):\n{}",
        failures.join("\n")
    );
    // Every page kind the server renders is exercised.
    for kind in [
        "home",
        "card",
        "set",
        "sealedProduct",
        "sealedBrowse",
        "precon",
        "keyword",
        "keywordIndex",
        "keywordHub",
        "rules",
        "rule",
        "rulesHub",
        "releases",
        "releasesHub",
        "preconStats",
        "commanderStats",
    ] {
        assert!(compared.contains(kind), "no golden case renders {kind}");
    }
}
