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
use super::tools::{
    ToolContext, ToolFailure,
    adjust::{self, Direction},
    art_tags, deck_cards, deck_move, deck_write, decks, holdings, keywords, life, precons,
    printings, products, releases, search,
};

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
remove_cards call. Quantities are deltas, never absolute counts; foil goes in `foil: true`; \
after a change, report the resulting counts the tool returned. To work on decks use list_decks \
and get_deck: a deck is addressed by its deck_id, its sections by name, and the deck's \
commander sits in the section named Commander. search_precons and get_precon read published \
preconstructed decklists (create_deck with from_precon starts a deck from one); search_products \
and get_product read sealed products, and only a product's `contains` cards are guaranteed \
contents. Before every call that changes anything (add_cards, remove_cards, create_deck, \
update_deck, delete_deck, add_deck_cards, remove_deck_cards, move_deck_cards, start_life_game, \
finish_life_game) show the user exactly what will change — for deck cards: name, set, collector \
number, quantity, foil or not, section, and which deck — and get their explicit confirmation; \
deleting a deck cannot be undone. TCGLense also tracks games with its life counter: to find the \
game being played, call list_life_games with status \"active\" — player ids come from that \
game; a player's deck is its deck_id from list_decks. Before start_life_game show the players, \
their decks or commanders, the format and starting life; before finish_life_game show the \
winner or draw (a finished game cannot be edited). The only exception to confirming first is \
change_life and undo_life_change, which need no second confirmation: call them only for a \
change the user has explicitly stated, never one you inferred or guessed, ask when the player, \
counter or amount is ambiguous, and report the resulting totals.";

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
        life::read::list_tool(),
        life::read::get_tool(),
        life::read::records_tool(),
        life::start::tool(),
        life::change::change_tool(),
        life::change::undo_tool(),
        life::finish::tool(),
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
            | life::start::NAME
            | life::change::CHANGE_NAME
            | life::change::UNDO_NAME
            | life::finish::NAME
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
            life::read::LIST_NAME => finish(life::read::list(&ctx, parse(arguments)?).await),
            life::read::GET_NAME => finish(life::read::get(&ctx, parse(arguments)?).await),
            life::read::RECORDS_NAME => finish(life::read::records(&ctx, parse(arguments)?).await),
            life::start::NAME => finish(life::start::run(&ctx, parse(arguments)?).await),
            life::change::CHANGE_NAME => {
                finish(life::change::change(&ctx, parse(arguments)?).await)
            }
            life::change::UNDO_NAME => finish(life::change::undo(&ctx, parse(arguments)?).await),
            life::finish::NAME => finish(life::finish::run(&ctx, parse(arguments)?).await),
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

    fn description(tool: &Tool) -> &str {
        tool.description.as_deref().unwrap_or_default()
    }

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
                "list_life_games",
                "get_life_game",
                "get_deck_records",
                "start_life_game",
                "change_life",
                "undo_life_change",
                "finish_life_game",
            ]
        );
        let writes: Vec<String> = tool_list()
            .iter()
            .filter(|t| is_write_tool(&t.name))
            .map(|t| t.name.to_string())
            .collect();
        assert_eq!(
            writes,
            [
                "add_cards",
                "remove_cards",
                "create_deck",
                "update_deck",
                "delete_deck",
                "add_deck_cards",
                "remove_deck_cards",
                "move_deck_cards",
                "start_life_game",
                "change_life",
                "undo_life_change",
                "finish_life_game",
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
                            | "undo_life_change"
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
            12
        );
    }

    /// The only write tools that do not ask for explicit confirmation first: the user's own
    /// stated life change is the instruction (`tools::life::STATED_CHANGE`).
    const STATED_CHANGE_TOOLS: [&str; 2] = ["change_life", "undo_life_change"];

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
            "start_life_game",
            "finish_life_game",
        ] {
            assert!(INSTRUCTIONS.contains(name), "{name}");
        }
        // Every write tool requires explicit confirmation — except exactly the stated-change
        // carve-out, pinned here so a new write tool cannot silently join it.
        let mut exempt = Vec::new();
        for tool in tool_list().into_iter().filter(|t| is_write_tool(&t.name)) {
            if STATED_CHANGE_TOOLS.contains(&tool.name.as_ref()) {
                exempt.push(tool.name.to_string());
                continue;
            }
            assert!(
                description(&tool).contains("explicit confirmation"),
                "{}",
                tool.name
            );
        }
        assert_eq!(exempt, STATED_CHANGE_TOOLS);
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
        let delete = deck_write::delete_tool();
        assert!(
            delete
                .description
                .as_deref()
                .is_some_and(|d| d.contains("cannot be undone"))
        );
        // The life-counter writes that confirm carry their own wording.
        assert!(description(&life::start::tool()).contains(tools::life::START_CONFIRMATION));
        assert!(description(&life::finish::tool()).contains(tools::life::FINISH_CONFIRMATION));
        assert!(description(&life::finish::tool()).contains("cannot be edited afterwards"));
        for phrase in ["seat", "deck or commander", "format", "starting life"] {
            assert!(
                description(&life::start::tool()).contains(phrase),
                "start_life_game must show {phrase}"
            );
        }
    }

    #[test]
    fn the_life_change_carve_out_is_the_stated_instruction_and_never_claims_confirmation() {
        let carve_out = [life::change::change_tool(), life::change::undo_tool()];
        assert_eq!(
            carve_out
                .iter()
                .map(|t| t.name.as_ref())
                .collect::<Vec<_>>(),
            STATED_CHANGE_TOOLS
        );
        for tool in carve_out {
            let text = description(&tool);
            assert!(text.contains(life::STATED_CHANGE), "{}", tool.name);
            assert!(text.contains("explicitly stated"), "{}", tool.name);
            assert!(
                text.contains("never one you inferred or guessed"),
                "{}",
                tool.name
            );
            assert!(text.contains("ambiguous"), "{}", tool.name);
            assert!(
                text.contains("report the resulting totals"),
                "{}",
                tool.name
            );
            assert!(!text.contains("explicit confirmation"), "{}", tool.name);
        }
        // The instructions carry the same carve-out, scoped to exactly these two tools.
        assert!(INSTRUCTIONS.contains(
            "The only exception to confirming first is change_life and undo_life_change, which \
             need no second confirmation"
        ));
        assert!(INSTRUCTIONS.contains("explicitly stated, never one you inferred or guessed"));
        assert!(INSTRUCTIONS.contains("list_life_games with status"));
        // A seat's deck comes from the deck-listing tool — there is no second way to name one.
        assert!(INSTRUCTIONS.contains("a player's deck is its deck_id from list_decks"));
        assert!(description(&life::start::tool()).contains("deck_id from list_decks"));
    }

    #[test]
    fn the_read_only_message_names_the_fix_for_every_write() {
        for via in [CredentialKind::OAuth, CredentialKind::ApiKey] {
            let message = read_only_message(via);
            assert!(message.contains("read-only"));
            assert!(message.contains("nothing was changed"));
            assert!(message.contains("To make changes"));
        }
    }
}
