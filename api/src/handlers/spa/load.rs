//! From a matched covered route to its page: the catalog reads, through the same in-process
//! cores the REST handlers and MCP tools use, then the head ([`super::pages`]) and the body
//! summary ([`super::summary`]).
//!
//! Every read is a bounded, indexed lookup by the URL's own key (a card / product id, a set
//! code, a precon slug), or no query at all (the keyword glossary and the Comprehensive Rules
//! are in memory). A definite "no such thing" — an unknown game, id, code, slug, keyword or
//! rule — is [`Outcome::NotFound`] (the handler answers `404`); any other failure is an `Err`
//! the handler turns into the plain shell (fail open). Nothing here reads the request beyond
//! its path and, for the rules contents, `?q=`.

use std::collections::HashMap;

use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QuerySelect};
use serde::{Serialize, de::DeserializeOwned};

use super::pages::{self, PageMeta, rule_label, rule_path, rules_path};
use super::routes::{Page, RouteMatch};
use super::structured::glossary_path;
use super::summary::{Item, Summary};
use super::text::{clip_text, js_trim, strip_mana_braces};
use super::wire::{MetaCard, MetaComponent, MetaKeyword, MetaPrecon, MetaProduct, MetaRuleLookup};
use crate::catalog::{self, GAMES, Game};
use crate::entities::product;
use crate::error::AppError;
use crate::handlers::catalog::{card_detail, product_components, set_detail};
use crate::handlers::precons::precon_detail;
use crate::handlers::shared::{load_card, load_product, load_set, product_response, set_name};
use crate::state::AppState;

/// What a covered URL resolves to.
pub(crate) enum Outcome {
    /// A real page: its head and its summary.
    Page(Box<PageMeta>, Summary),
    /// The URL names nothing (unknown game / id / code / slug / keyword / rule).
    NotFound,
    /// A real page the server leaves to the client (the rules contents mid-search).
    Shell,
}

/// The longest oracle / rule text a summary quotes.
const MAX_SUMMARY_TEXT: usize = 600;

/// `Ok(None)` for the API's 404, the value otherwise; any other error passes through.
fn found<T>(result: Result<T, AppError>) -> Result<Option<T>, AppError> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(AppError::NotFound(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Read a DTO back through its wire JSON into a page view (see [`super::wire`]).
fn view<T: DeserializeOwned>(dto: &impl Serialize) -> Result<T, AppError> {
    let json = serde_json::to_value(dto)
        .map_err(|e| AppError::Internal(format!("serialise page DTO: {e}")))?;
    serde_json::from_value(json).map_err(|e| AppError::Internal(format!("read page DTO: {e}")))
}

fn page(meta: PageMeta, summary: Summary) -> Outcome {
    Outcome::Page(Box::new(meta), summary)
}

/// Resolve a covered route. `query` is the raw query string (read only by the rules contents).
pub(crate) async fn resolve(
    state: &AppState,
    origin: &str,
    route: &RouteMatch,
    query: Option<&str>,
) -> Result<Outcome, AppError> {
    let param = |i: usize| route.params.get(i).map(String::as_str).unwrap_or_default();
    // The game param of every game-scoped page; an unknown game is a 404 before any query.
    let game = || catalog::find(param(0));

    Ok(match route.page {
        Page::Home => page(pages::home(), home_summary()),
        Page::KeywordHub => {
            let summary = Summary::new("Keyword glossaries")
                .para(pages::keyword_hub().description.unwrap_or_default())
                .items(
                    GAMES
                        .iter()
                        .filter(|g| !catalog::keywords::glossary(g.id).is_empty())
                        .map(|g| {
                            Item::link(format!("{} keyword glossary", g.name), glossary_path(g.id))
                        }),
                );
            page(pages::keyword_hub(), summary)
        }
        Page::RulesHub => {
            let summary = Summary::new("Comprehensive Rules")
                .para(pages::rules_hub().description.unwrap_or_default())
                .items(
                    GAMES
                        .iter()
                        .filter(|g| catalog::rules::rulebook(g.id).is_some())
                        .map(|g| {
                            Item::link(format!("{} Comprehensive Rules", g.name), rules_path(g.id))
                        }),
                );
            page(pages::rules_hub(), summary)
        }
        Page::ReleasesHub => {
            let summary = Summary::new("Release calendar")
                .para(pages::releases_hub().description.unwrap_or_default())
                .items(GAMES.iter().map(|g| {
                    Item::link(
                        format!("{} release calendar", g.name),
                        format!("/releases/{}", g.id),
                    )
                }));
            page(pages::releases_hub(), summary)
        }
        Page::Releases => match game() {
            None => Outcome::NotFound,
            Some(g) => {
                let meta = pages::releases(g.id, g.name);
                let summary = Summary::new(format!("{} release calendar", g.name))
                    .para(meta.description.clone().unwrap_or_default());
                page(meta, summary)
            }
        },
        Page::PreconStats => match game() {
            None => Outcome::NotFound,
            Some(g) => {
                let meta = pages::precon_stats(g.id, g.name);
                let summary = Summary::new(format!("{} preconstructed deck statistics", g.name))
                    .para(meta.description.clone().unwrap_or_default())
                    .item(Item::link(
                        format!("{} statistics", g.name),
                        format!("/stats/{}", g.id),
                    ))
                    .item(Item::link(
                        format!("{} preconstructed decks", g.name),
                        format!("/decks/{}/precons", g.id),
                    ));
                page(meta, summary)
            }
        },
        Page::CommanderStats => match game() {
            None => Outcome::NotFound,
            Some(g) => {
                let meta = pages::commander_stats(g.id, g.name);
                let summary = Summary::new(format!("{} commander landscape", g.name))
                    .para(meta.description.clone().unwrap_or_default())
                    .item(Item::link(
                        format!("{} statistics", g.name),
                        format!("/stats/{}", g.id),
                    ));
                page(meta, summary)
            }
        },
        Page::KeywordIndex => match game() {
            None => Outcome::NotFound,
            Some(g) => keyword_index(origin, g),
        },
        Page::Keyword => match game() {
            None => Outcome::NotFound,
            Some(g) => keyword(origin, g, param(1))?,
        },
        Page::Rules => match game().zip(catalog::rules::rulebook(param(0))) {
            None => Outcome::NotFound,
            // A search is the client's to title (`“q” — …`); serve it the plain shell.
            Some(_) if searching(query) => Outcome::Shell,
            Some((g, book)) => {
                let meta = pages::rules(g.id, g.name);
                let summary = Summary::new(format!("{} Comprehensive Rules", g.name))
                    .para(meta.description.clone().unwrap_or_default())
                    .items(book.contents().into_iter().map(|section| {
                        Item::link(
                            format!("{} {}", section.number, section.text),
                            rule_path(g.id, &section.number),
                        )
                    }));
                page(meta, summary)
            }
        },
        Page::Rule => match game().zip(catalog::rules::rulebook(param(0))) {
            None => Outcome::NotFound,
            Some((g, book)) => match book.lookup(param(1)) {
                None => Outcome::NotFound,
                Some(lookup) => {
                    let meta_view: MetaRuleLookup = view(&lookup)?;
                    let meta = pages::rule(origin, g.id, &meta_view);
                    let rule = &meta_view.rule;
                    let summary = Summary::new(rule_label(rule, 80))
                        .para(clip_text(&strip_mana_braces(&rule.text), MAX_SUMMARY_TEXT))
                        .items(meta_view.children.iter().map(|child| {
                            Item::link(rule_label(child, 80), rule_path(g.id, &child.number))
                        }));
                    page(meta, summary)
                }
            },
        },
        Page::Card => match game() {
            None => Outcome::NotFound,
            Some(g) => match found(load_card(state, g.id, param(1)).await)? {
                None => Outcome::NotFound,
                Some(row) => {
                    let detail = card_detail(state, row).await?;
                    let card: MetaCard = view(&detail)?;
                    let meta = pages::card(origin, g.id, &card);
                    page(meta.clone(), card_summary(g, &card, &meta))
                }
            },
        },
        Page::Set => match game() {
            None => Outcome::NotFound,
            Some(g) => match found(load_set(state, g.id, param(1)).await)? {
                None => Outcome::NotFound,
                Some(row) => {
                    let set = set_detail(state, g.id, row).await?;
                    let meta = pages::set(g.id, param(1), &set.name);
                    let mut facts = vec![format!("{} cards", set.card_count)];
                    if let Some(date) = set.released_at.as_deref().filter(|d| !d.is_empty()) {
                        facts.push(format!("released {date}"));
                    }
                    let summary = Summary::new(set.name.clone())
                        .para(meta.description.clone().unwrap_or_default())
                        .para(format!("{}.", facts.join(" · ")))
                        .item(Item::link(
                            format!("All {} sets", g.name),
                            format!("/cards/{}", g.id),
                        ));
                    page(meta, summary)
                }
            },
        },
        Page::SealedProduct => match game() {
            None => Outcome::NotFound,
            Some(g) => match found(load_product(state, g.id, param(1)).await)? {
                None => Outcome::NotFound,
                Some(row) => {
                    let components = product_components(state, g.id, &row).await?;
                    // `product_response` reads one entry of the game's set-name map — the
                    // product's own set — so fetch just that one by its key, not the table.
                    let names: HashMap<String, String> = set_name(state, g.id, &row.set_code)
                        .await?
                        .map(|name| (row.set_code.clone(), name))
                        .into_iter()
                        .collect();
                    let product: MetaProduct = view(&product_response(row, &names))?;
                    let meta_components: Vec<MetaComponent> = view(&components)?;
                    let meta = pages::sealed_product(origin, g.id, &product, &meta_components);
                    let summary =
                        Summary::new(product.name.clone())
                            .para(meta.description.clone().unwrap_or_default())
                            .items(meta_components.iter().filter(|c| !c.name.is_empty()).map(
                                |c| {
                                    let text = format!("{}× {}", c.quantity, c.name);
                                    match (&c.product, &c.card) {
                                        (Some(p), _) => {
                                            Item::link(text, format!("/sealed/{}/{}", g.id, p.id))
                                        }
                                        (None, Some(card)) => Item::link(
                                            text,
                                            format!("/cards/{}/cards/{}", g.id, card.id),
                                        ),
                                        (None, None) => Item::text(text),
                                    }
                                },
                            ));
                    page(meta, summary)
                }
            },
        },
        Page::SealedSet => match game() {
            None => Outcome::NotFound,
            Some(g) => sealed_set(state, g, param(1)).await?,
        },
        Page::Precon => match game() {
            None => Outcome::NotFound,
            Some(g) => match found(precon_detail(state, g.id, param(1)).await)? {
                None => Outcome::NotFound,
                Some(detail) => {
                    let precon: MetaPrecon = view(&detail)?;
                    let meta = pages::precon(origin, g.id, g.name, &precon);
                    let summary = Summary::new(precon.name.clone())
                        .para(meta.description.clone().unwrap_or_default())
                        .items(detail.cards.iter().map(|entry| {
                            Item::link(
                                format!("{}× {}", entry.quantity, entry.card.name),
                                format!("/cards/{}/cards/{}", g.id, entry.card.id),
                            )
                        }));
                    page(meta, summary)
                }
            },
        },
        Page::ShellOnly => Outcome::Shell,
    })
}

/// Whether the rules contents URL carries a non-blank `?q=` (the client's committed search:
/// `route.query.q`, trimmed).
fn searching(query: Option<&str>) -> bool {
    query.is_some_and(|q| {
        url::form_urlencoded::parse(q.as_bytes())
            .any(|(key, value)| key == "q" && !js_trim(&value).is_empty())
    })
}

fn home_summary() -> Summary {
    Summary::new("TCGLense")
        .para(pages::HOME_DESCRIPTION)
        .items([
            Item::link("Cards", "/cards"),
            Item::link("Sealed products", "/sealed"),
            Item::link("Preconstructed decks", "/precons"),
            Item::link("Keyword glossary", "/keywords"),
            Item::link("Comprehensive Rules", "/rules"),
            Item::link("Release calendar", "/releases"),
        ])
}

fn card_summary(game: &Game, card: &MetaCard, meta: &PageMeta) -> Summary {
    let oracle = if card.faces.is_empty() {
        card.oracle_text.clone().unwrap_or_default()
    } else {
        card.faces
            .iter()
            .filter_map(|f| f.oracle_text.clone())
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join(" // ")
    };
    Summary::new(card.name.clone())
        .para(meta.description.clone().unwrap_or_default())
        .para(clip_text(&strip_mana_braces(&oracle), MAX_SUMMARY_TEXT))
        .item(Item::link(
            card.set_name.clone(),
            format!("/cards/{}/sets/{}", game.id, card.set_code),
        ))
        .item(Item::link(
            format!("All {} cards", game.name),
            format!("/cards/{}/cards", game.id),
        ))
}

fn keyword_index(origin: &str, game: &Game) -> Outcome {
    let meta = pages::keyword_index(origin, game.id, game.name);
    let count = catalog::keywords::glossary(game.id).len();
    let summary = Summary::new(format!("{} keyword glossary", game.name))
        .para(meta.description.clone().unwrap_or_default())
        .para(format!(
            "{count} keywords, ability words and keyword actions."
        ));
    page(meta, summary)
}

fn keyword(origin: &str, game: &Game, slug: &str) -> Result<Outcome, AppError> {
    // The page normalises the URL's slug before looking it up (`keywordSlug`, the twin of
    // `slugify`), then redirects to the canonical one — so `/First-Strike` is a real page.
    let wanted = catalog::keywords::slugify(slug);
    let Some(entry) = catalog::keywords::glossary(game.id)
        .iter()
        .find(|e| e.slug == wanted)
    else {
        return Ok(Outcome::NotFound);
    };
    let keyword: MetaKeyword = view(entry)?;
    let meta = pages::keyword(origin, game.id, game.name, &keyword);
    let mut summary = Summary::new(entry.name.clone())
        .para(strip_mana_braces(&entry.text))
        .item(Item::link(
            format!("{} keyword glossary", game.name),
            glossary_path(game.id),
        ));
    if let Some(rule) = &entry.rule {
        summary = summary.item(Item::link(
            format!("Comprehensive Rules {rule}"),
            rule_path(game.id, rule),
        ));
    }
    Ok(page(meta, summary))
}

/// The set-scoped sealed browse: a real page when the game holds a product in that set (the
/// client's facet list is exactly the set codes products carry), named by the catalog set of
/// that code when there is one, else the upper-cased code — as the client resolves it. The
/// code is matched case-insensitively (lowercased, as stored — like `load_set` and the
/// products listing's `?set=`), and the canonical and links use the lowercased code.
async fn sealed_set(state: &AppState, game: &Game, code: &str) -> Result<Outcome, AppError> {
    let code = code.to_lowercase();
    let held: Option<i32> = product::Entity::find()
        .select_only()
        .column(product::Column::Id)
        .filter(product::Column::Game.eq(game.id))
        .filter(product::Column::SetCode.eq(code.as_str()))
        .into_tuple()
        .one(&state.db)
        .await?;
    if held.is_none() {
        return Ok(Outcome::NotFound);
    }
    let set_name = set_name(state, game.id, &code).await?;
    let has_card_set = set_name.is_some();
    let name = set_name.unwrap_or_else(|| code.to_uppercase());
    let meta = pages::sealed_set(game.id, game.name, &code, &name);
    let mut summary = Summary::new(format!("{name} sealed products"))
        .para(meta.description.clone().unwrap_or_default());
    if has_card_set {
        summary = summary.item(Item::link(
            format!("{name} cards"),
            format!("/cards/{}/sets/{code}", game.id),
        ));
    }
    summary = summary.item(Item::link(
        format!("All {} sealed products", game.name),
        format!("/sealed/{}/products", game.id),
    ));
    Ok(page(meta, summary))
}

#[cfg(test)]
mod tests {
    use super::searching;

    #[test]
    fn only_a_non_blank_q_is_a_search() {
        assert!(!searching(None));
        assert!(!searching(Some("")));
        assert!(!searching(Some("q=")));
        assert!(!searching(Some("q=+%20")));
        assert!(!searching(Some("page=2")));
        assert!(searching(Some("q=trample")));
        assert!(searching(Some("x=1&q=first+strike")));
    }
}
