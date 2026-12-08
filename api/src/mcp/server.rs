//! The `rmcp` server handler: server identity + instructions, the tool list, and the one
//! dispatch seam every `tools/call` goes through — which is where write scope is enforced
//! for every write tool (`/api/mcp` is a single POST route, so scope cannot be the
//! extractor the way it is on REST).

use std::sync::Arc;

use rmcp::{
    ErrorData, RoleServer, ServerHandler,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
        JsonObject, ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig,
        Tool,
    },
    service::RequestContext,
};
use serde::{Serialize, de::DeserializeOwned};

use crate::state::AppState;

use super::auth::{CredentialKind, McpPrincipal};
use super::dto::Links;
use super::tools::deck_analysis;
use super::tools::deck_folders;
use super::tools::deck_to_collection;
use super::tools::{
    ToolContext, ToolFailure,
    adjust::{self, Direction},
    art_tags, deck_cards, deck_move, deck_write, decks, holdings, keywords, precons, printings,
    product_adjust, product_holdings, products, releases, search,
};
use super::tools::{deck_printings, deck_section_write};

/// Shown to the assistant at connect (`initialize` / `server/discover`).
pub const INSTRUCTIONS: &str = "TCGLense is a trading-card collection tracker. To add cards, \
call search_cards once with all the names the user gave and pick the best match per name: the \
first result is the newest printing unless you named a set, so when the user wants a particular \
printing put its set code (and collector number) in the query or use list_printings. When the \
user describes a card by its artwork or other traits, call search_art_tags for the things \
depicted, then search_cards with a filter such as art:<slug> set:<code> t:<type> (several \
art: terms narrow). To explain a rules keyword (such as ward), call search_keywords with its \
name; for cards that have one, filter search_cards with kw:<name>. For what is releasing soon or \
recently (sets, precon decks, Secret Lair drops), call list_releases with a date window: its \
dates are the catalog's own, and a drop's sale time is only the usual one. Always show the \
user the exact cards you intend to change — name, set, collector number, quantity, foil or \
not, and the image link — and get their explicit confirmation before every add_cards or \
remove_cards call. Quantities are deltas, never absolute counts; foil goes in `foil: true`; after a change, report the resulting counts the tool \
returned. To work on decks use list_decks and get_deck: a deck is addressed by its deck_id, its \
sections by name, and the deck's commander sits in the section named Commander. \
search_precons and get_precon read published preconstructed decklists (create_deck with \
from_precon starts a deck from one); search_products and get_product read sealed products, and \
only a product's `contains` cards are guaranteed contents. Before every call that changes \
anything (add_cards, remove_cards, create_deck, update_deck, delete_deck, add_deck_cards, \
remove_deck_cards, move_deck_cards) show the user exactly what will change — for deck cards: \
name, set, collector number, quantity, foil or not, section, and which deck — and get their \
explicit confirmation; deleting a deck cannot be undone.";

/// The message a read-only credential gets from a write tool (nothing is written).
fn read_only_message(via: CredentialKind) -> &'static str {
    match via {
        CredentialKind::OAuth => {
            "This connection is read-only, so nothing was changed. To make changes, reconnect \
             TCGLense and allow changes (the write permission)."
        }
        CredentialKind::ApiKey => {
            "This API key is read-only, so nothing was changed. To make changes, connect \
             with a read_write API key."
        }
    }
}

/// The MCP server. Cheap to clone: the SDK builds one per request.
#[derive(Clone)]
pub struct TcgLenseMcp {
    state: AppState,
    links: Arc<Links>,
    tools: Arc<Vec<Tool>>,
}

impl TcgLenseMcp {
    pub fn new(state: AppState) -> Self {
        let links = Arc::new(Links::new(&state.config.public_site_url));
        Self {
            state,
            links,
            tools: Arc::new(tool_list()),
        }
    }
}

/// Every tool, in a fixed order (the spec asks for a deterministic list).
pub fn tool_list() -> Vec<Tool> {
    vec![
        search::tool(),
        printings::tool(),
        art_tags::tool(),
        keywords::tool(),
        releases::tool(),
        holdings::tool(),
        adjust::add_tool(),
        adjust::remove_tool(),
        precons::search_tool(),
        precons::get_tool(),
        products::search_tool(),
        products::get_tool(),
        decks::list_tool(),
        decks::get_tool(),
        deck_write::create_tool(),
        deck_write::update_tool(),
        deck_write::delete_tool(),
        deck_cards::add_tool(),
        deck_cards::remove_tool(),
        deck_move::tool(),
        deck_folders::list_tool(),
        deck_folders::create_tool(),
        deck_folders::rename_tool(),
        deck_folders::delete_tool(),
        deck_folders::move_tool(),
        deck_section_write::create_tool(),
        deck_section_write::update_tool(),
        deck_section_write::delete_tool(),
        deck_section_write::reorder_tool(),
        deck_printings::tool(),
        product_holdings::get_tool(),
        product_holdings::list_tool(),
        product_adjust::add_tool(),
        product_adjust::remove_tool(),
        deck_analysis::tool(),
        deck_to_collection::tool(),
    ]
}

/// Whether a tool writes — the one list the dispatch's scope check reads.
fn is_write_tool(name: &str) -> bool {
    matches!(
        name,
        adjust::ADD_NAME
            | adjust::REMOVE_NAME
            | deck_write::CREATE_NAME
            | deck_write::UPDATE_NAME
            | deck_write::DELETE_NAME
            | deck_cards::ADD_NAME
            | deck_cards::REMOVE_NAME
            | deck_move::NAME
            | deck_folders::CREATE_NAME
            | deck_folders::RENAME_NAME
            | deck_folders::DELETE_NAME
            | deck_folders::MOVE_NAME
            | deck_section_write::CREATE_NAME
            | deck_section_write::UPDATE_NAME
            | deck_section_write::DELETE_NAME
            | deck_section_write::REORDER_NAME
            | deck_printings::NAME
            | product_adjust::ADD_NAME
            | product_adjust::REMOVE_NAME
            | deck_to_collection::NAME
    )
}

/// A successful result: `structuredContent` plus the same JSON as a text block.
fn success<T: Serialize>(value: T) -> Result<CallToolResult, ErrorData> {
    let value = serde_json::to_value(value)
        .map_err(|e| ErrorData::internal_error(format!("serialize result: {e}"), None))?;
    Ok(CallToolResult::structured(value))
}

/// A tool-level failure the assistant can read (`isError: true`).
fn failure(message: impl Into<String>) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(message.into())])
}

/// Deserialise a call's arguments; a shape that does not fit is `-32602`.
fn parse<T: DeserializeOwned>(arguments: Option<JsonObject>) -> Result<T, ErrorData> {
    let value = serde_json::Value::Object(arguments.unwrap_or_default());
    serde_json::from_value(value)
        .map_err(|e| ErrorData::invalid_params(format!("invalid arguments: {e}"), None))
}

/// Fold a tool's outcome into a call result.
fn finish<T: Serialize>(outcome: Result<T, ToolFailure>) -> Result<CallToolResult, ErrorData> {
    match outcome {
        Ok(value) => success(value),
        Err(ToolFailure(message)) => Ok(failure(message)),
    }
}

impl TcgLenseMcp {
    async fn dispatch(
        &self,
        request: CallToolRequestParams,
        principal: &McpPrincipal,
    ) -> Result<CallToolResult, ErrorData> {
        let name = request.name.as_ref();
        if !self.tools.iter().any(|tool| tool.name == name) {
            return Err(ErrorData::invalid_params(
                format!("unknown tool: {name}"),
                None,
            ));
        }
        // The write-scope seam: every write tool is refused here for a read-only credential,
        // before its arguments are even read — so nothing can be written.
        if is_write_tool(name) && !principal.can_write {
            return Ok(failure(read_only_message(principal.via)));
        }

        let ctx = ToolContext {
            state: &self.state,
            principal,
            links: &self.links,
        };
        let arguments = request.arguments;
        match name {
            search::NAME => finish(search::run(&ctx, parse(arguments)?).await),
            printings::NAME => finish(printings::run(&ctx, parse(arguments)?).await),
            art_tags::NAME => finish(art_tags::run(&ctx, parse(arguments)?).await),
            keywords::NAME => finish(keywords::run(&ctx, parse(arguments)?).await),
            releases::NAME => finish(releases::run(&ctx, parse(arguments)?).await),
            holdings::NAME => finish(holdings::run(&ctx, parse(arguments)?).await),
            adjust::ADD_NAME => finish(adjust::run(&ctx, parse(arguments)?, Direction::Add).await),
            adjust::REMOVE_NAME => {
                finish(adjust::run(&ctx, parse(arguments)?, Direction::Remove).await)
            }
            precons::SEARCH_NAME => finish(precons::search(&ctx, parse(arguments)?).await),
            precons::GET_NAME => finish(precons::get(&ctx, parse(arguments)?).await),
            products::SEARCH_NAME => finish(products::search(&ctx, parse(arguments)?).await),
            products::GET_NAME => finish(products::get(&ctx, parse(arguments)?).await),
            decks::LIST_NAME => finish(decks::list(&ctx, parse(arguments)?).await),
            decks::GET_NAME => finish(decks::get(&ctx, parse(arguments)?).await),
            deck_write::CREATE_NAME => finish(deck_write::create(&ctx, parse(arguments)?).await),
            deck_write::UPDATE_NAME => finish(deck_write::update(&ctx, parse(arguments)?).await),
            deck_write::DELETE_NAME => finish(deck_write::delete(&ctx, parse(arguments)?).await),
            deck_cards::ADD_NAME => {
                finish(deck_cards::run(&ctx, parse(arguments)?, deck_cards::Direction::Add).await)
            }
            deck_cards::REMOVE_NAME => finish(
                deck_cards::run(&ctx, parse(arguments)?, deck_cards::Direction::Remove).await,
            ),
            deck_move::NAME => finish(deck_move::run(&ctx, parse(arguments)?).await),
            deck_folders::LIST_NAME => finish(deck_folders::list(&ctx, parse(arguments)?).await),
            deck_folders::CREATE_NAME => {
                finish(deck_folders::create(&ctx, parse(arguments)?).await)
            }
            deck_folders::RENAME_NAME => {
                finish(deck_folders::rename(&ctx, parse(arguments)?).await)
            }
            deck_folders::DELETE_NAME => {
                finish(deck_folders::delete(&ctx, parse(arguments)?).await)
            }
            deck_folders::MOVE_NAME => {
                finish(deck_folders::move_deck(&ctx, parse(arguments)?).await)
            }
            deck_section_write::CREATE_NAME => {
                finish(deck_section_write::create(&ctx, parse(arguments)?).await)
            }
            deck_section_write::UPDATE_NAME => {
                finish(deck_section_write::update(&ctx, parse(arguments)?).await)
            }
            deck_section_write::DELETE_NAME => {
                finish(deck_section_write::delete(&ctx, parse(arguments)?).await)
            }
            deck_section_write::REORDER_NAME => {
                finish(deck_section_write::reorder(&ctx, parse(arguments)?).await)
            }
            deck_printings::NAME => finish(deck_printings::run(&ctx, parse(arguments)?).await),
            product_holdings::GET_NAME => {
                finish(product_holdings::get(&ctx, parse(arguments)?).await)
            }
            product_holdings::LIST_NAME => {
                finish(product_holdings::list(&ctx, parse(arguments)?).await)
            }
            product_adjust::ADD_NAME => {
                finish(product_adjust::run(&ctx, parse(arguments)?, Direction::Add).await)
            }
            product_adjust::REMOVE_NAME => {
                finish(product_adjust::run(&ctx, parse(arguments)?, Direction::Remove).await)
            }
            deck_analysis::NAME => finish(deck_analysis::run(&ctx, parse(arguments)?).await),
            deck_to_collection::NAME => {
                finish(deck_to_collection::run(&ctx, parse(arguments)?).await)
            }
            _ => Err(ErrorData::invalid_params(
                format!("unknown tool: {name}"),
                None,
            )),
        }
    }
}

impl ServerHandler for TcgLenseMcp {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(
                Implementation::new("tcglense", env!("CARGO_PKG_VERSION")).with_title("TCGLense"),
            )
            .with_instructions(INSTRUCTIONS)
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(self.tools.as_ref().clone()))
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        self.tools.iter().find(|tool| tool.name == name).cloned()
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        // The auth middleware put the principal on the HTTP request; the SDK hands every
        // call that request's parts.
        let Some(principal) = context
            .extensions
            .get::<axum::http::request::Parts>()
            .and_then(McpPrincipal::from_parts)
            .cloned()
        else {
            return Ok(failure("not authenticated").into());
        };
        Ok(self.dispatch(request, &principal).await?.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tool_list_is_fixed_and_writes_are_flagged() {
        let names: Vec<String> = tool_list().iter().map(|t| t.name.to_string()).collect();
        assert_eq!(
            names,
            [
                "search_cards",
                "list_printings",
                "search_art_tags",
                "search_keywords",
                "list_releases",
                "get_holdings",
                "add_cards",
                "remove_cards",
                "search_precons",
                "get_precon",
                "search_products",
                "get_product",
                "list_decks",
                "get_deck",
                "create_deck",
                "update_deck",
                "delete_deck",
                "add_deck_cards",
                "remove_deck_cards",
                "move_deck_cards",
                "list_deck_folders",
                "create_deck_folder",
                "rename_deck_folder",
                "delete_deck_folder",
                "move_deck_to_folder",
                "create_deck_section",
                "update_deck_section",
                "delete_deck_section",
                "reorder_deck_sections",
                "change_deck_card_printings",
                "get_product_holdings",
                "list_product_holdings",
                "add_products",
                "remove_products",
                "get_deck_analysis",
                "add_deck_to_collection",
            ]
        );
        for tool in tool_list() {
            let annotations = tool.annotations.expect("annotated");
            assert_eq!(
                annotations.read_only_hint,
                Some(!is_write_tool(&tool.name)),
                "{}",
                tool.name
            );
            assert_eq!(annotations.open_world_hint, Some(false));
            if is_write_tool(&tool.name) {
                assert_eq!(annotations.idempotent_hint, Some(false), "{}", tool.name);
                assert_eq!(
                    annotations.destructive_hint,
                    Some(matches!(
                        tool.name.as_ref(),
                        "remove_cards"
                            | "remove_deck_cards"
                            | "delete_deck"
                            | "update_deck"
                            | "rename_deck_folder"
                            | "delete_deck_folder"
                            | "update_deck_section"
                            | "delete_deck_section"
                            | "change_deck_card_printings"
                            | "remove_products"
                    )),
                    "{}",
                    tool.name
                );
            }
        }
        assert_eq!(
            tool_list()
                .iter()
                .filter(|t| is_write_tool(&t.name))
                .count(),
            20
        );
    }

    #[test]
    fn instructions_and_write_tools_require_confirmation() {
        use crate::mcp::tools;

        assert!(INSTRUCTIONS.contains("explicit confirmation"));
        assert!(
            INSTRUCTIONS
                .contains("name, set, collector number, quantity, foil or not, and the image link")
        );
        for name in [
            "add_cards",
            "remove_cards",
            "create_deck",
            "update_deck",
            "delete_deck",
            "add_deck_cards",
            "remove_deck_cards",
            "move_deck_cards",
        ] {
            assert!(INSTRUCTIONS.contains(name), "{name}");
        }
        for tool in tool_list().into_iter().filter(|t| is_write_tool(&t.name)) {
            assert!(
                tool.description
                    .as_deref()
                    .is_some_and(|d| d.contains("explicit confirmation")),
                "{}",
                tool.name
            );
        }
        // The deck write tools carry the deck wording itself, not just "explicit
        // confirmation": the fields the user is shown, the section and the deck included.
        assert!(tools::DECK_CONFIRMATION.contains("section, and which deck"));
        assert!(tools::DECK_CONFIRMATION.contains("explicit confirmation"));
        assert!(INSTRUCTIONS.contains("section, and which deck"));
        assert!(INSTRUCTIONS.contains("cannot be undone"));
        for name in [
            "create_deck",
            "update_deck",
            "delete_deck",
            "add_deck_cards",
            "remove_deck_cards",
            "move_deck_cards",
            "change_deck_card_printings",
        ] {
            let tool = tool_list()
                .into_iter()
                .find(|t| t.name == name)
                .unwrap_or_else(|| panic!("{name} is listed"));
            assert!(
                tool.description
                    .as_deref()
                    .is_some_and(|d| d.contains(tools::DECK_CONFIRMATION)),
                "{name}"
            );
        }
        // The sealed-product write tools carry the sealed wording: which products, on which
        // list.
        assert!(tools::PRODUCT_CONFIRMATION.contains("which list"));
        for tool in [product_adjust::add_tool(), product_adjust::remove_tool()] {
            assert!(
                tool.description
                    .as_deref()
                    .is_some_and(|d| d.contains(tools::PRODUCT_CONFIRMATION)),
                "{}",
                tool.name
            );
        }
        let delete = deck_write::delete_tool();
        assert!(
            delete
                .description
                .as_deref()
                .is_some_and(|d| d.contains("cannot be undone"))
        );
        // The section write tools carry the section wording; the deletion says where the
        // cards go and that the last section stays; the update says what the flag means.
        assert!(tools::SECTION_CONFIRMATION.contains("which deck and section"));
        assert!(tools::SECTION_CONFIRMATION.contains("explicit confirmation"));
        let description = |tool: Tool| tool.description.unwrap_or_default().to_string();
        for tool in [
            deck_section_write::create_tool(),
            deck_section_write::update_tool(),
            deck_section_write::delete_tool(),
            deck_section_write::reorder_tool(),
        ] {
            let name = tool.name.to_string();
            assert!(
                description(tool).contains(tools::SECTION_CONFIRMATION),
                "{name}"
            );
        }
        let delete = description(deck_section_write::delete_tool());
        assert!(delete.contains("re-filed into the deck's first remaining section"));
        assert!(delete.contains("merged with copies"));
        assert!(delete.contains("last section of a deck cannot be deleted"));
        let update = description(deck_section_write::update_tool());
        assert!(update.contains("don't count as part of the deck"));
    }

    #[test]
    fn the_folder_write_tools_carry_the_folder_confirmation() {
        use crate::mcp::tools;

        assert!(tools::FOLDER_CONFIRMATION.contains("explicit confirmation"));
        for name in [
            "create_deck_folder",
            "rename_deck_folder",
            "delete_deck_folder",
            "move_deck_to_folder",
        ] {
            assert!(is_write_tool(name), "{name}");
            let tool = tool_list()
                .into_iter()
                .find(|t| t.name == name)
                .unwrap_or_else(|| panic!("{name} is listed"));
            assert!(
                tool.description
                    .as_deref()
                    .is_some_and(|d| d.ends_with(tools::FOLDER_CONFIRMATION)),
                "{name}"
            );
        }
        assert!(!is_write_tool("list_deck_folders"));
        // Deleting a folder keeps its decks: the description says so.
        let delete = deck_folders::delete_tool();
        let description = delete.description.as_deref().unwrap_or_default();
        assert!(description.contains("decks are kept"), "{description}");
        assert!(description.contains("unfiled"), "{description}");
    }

    #[test]
    fn add_deck_to_collection_is_an_additive_write_that_warns_it_repeats() {
        use crate::mcp::tools;

        assert!(is_write_tool("add_deck_to_collection"));
        assert!(tools::COLLECTION_ADD_CONFIRMATION.contains("explicit confirmation"));
        let tool = deck_to_collection::tool();
        let annotations = tool.annotations.clone().expect("annotated");
        assert_eq!(annotations.destructive_hint, Some(false));
        assert_eq!(annotations.idempotent_hint, Some(false));
        let description = tool.description.as_deref().unwrap_or_default();
        assert!(
            description.ends_with(tools::COLLECTION_ADD_CONFIRMATION),
            "{description}"
        );
        for phrase in [
            "maybeboards don't count",
            "NOT idempotent",
            "twice adds everything twice",
            "does not touch the wish list or the deck",
            "10 a minute",
        ] {
            assert!(description.contains(phrase), "{phrase}: {description}");
        }
    }
}
