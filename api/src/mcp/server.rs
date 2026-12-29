//! The `rmcp` server handler: server identity + instructions, the tool list, and the one
//! dispatch seam every `tools/call` goes through — which is where write scope is enforced
//! for every write tool (`/api/mcp` is a single POST route, so scope cannot be the
//! extractor the way it is on REST). It also wires the prompts ([`super::prompts`]) and the
//! deck resources ([`super::resources`]), both read-only, to the same request principal.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, LazyLock};

use rmcp::{
    ErrorData, RoleServer, ServerHandler,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock,
        GetPromptRequestParams, GetPromptResponse, Implementation, JsonObject, ListPromptsResult,
        ListResourceTemplatesResult, ListResourcesResult, ListToolsResult, PaginatedRequestParams,
        ReadResourceRequestParams, ReadResourceResponse, ServerCapabilities, ServerConfig, Tool,
    },
    service::RequestContext,
};
use serde::{Serialize, de::DeserializeOwned};

use crate::state::AppState;

use super::auth::{CredentialKind, McpPrincipal};
use super::dto::Links;
use super::seal::DeckSeal;
use super::tools::{
    ToolContext, ToolFailure, account,
    adjust::{self, Direction},
    alerts, art_tags, binders, buildable_precons, buy_list, card_detail, card_printings,
    catalog_info, deck_analysis, deck_cards, deck_compare, deck_containing, deck_copy,
    deck_folders, deck_move, deck_needed, deck_printings, deck_section_write, deck_shared,
    deck_snapshots, deck_to_collection, deck_write, decks, holdings, holdings_analysis,
    holdings_list, keywords, leagues, life, oracle_tags, play, precons, printers, printings,
    product_adjust, product_analysis, product_holdings, products, public_profile, releases, rules,
    search, sets, sharing,
    transfer::{collection_import, deck_export, deck_import, holdings_export},
};
use super::{prompts, resources};

/// Shown to the assistant at connect (`initialize` / `server/discover`): what TCGLense is,
/// the safety rules (the generic confirmation rule, the preview rule and the two carve-outs,
/// stated once here and again in each tool's own closing sentence), a few conventions and
/// where to start. Each tool's description is its manual and carries the detail — what to
/// show before a change, the snapshot workflow, how to play at the table, the deck seal.
///
/// Capped at [`INSTRUCTIONS_MAX_CHARS`] (a test pins it): clients cut server instructions
/// (Claude Code at 4096 characters, mid-sentence), so anything past the cap may never reach
/// the model. Order is importance — the safety rules first. Tool descriptions are not cut.
pub const INSTRUCTIONS: &str = "TCGLense tracks trading-card collections, wish lists, decks, \
sealed products, prices and games (Magic: The Gathering). Each tool's description is its manual.

Changes need the user's go-ahead. Before calling any tool that changes something, show the user \
exactly what will change — the tool's description says what to show — and get their explicit \
confirmation. Where a tool takes `preview: true`, call it with that first, show the user the \
result, and make the real call only after their explicit confirmation; a preview writes nothing \
and answers what the real call would, but still needs a write-capable connection and counts \
against the same rate limits. No other tool takes `preview`, and a tool that changes anything \
refuses an argument it does not list. The only exceptions: change_life and undo_life_change, \
which you call only for a change the user has explicitly stated, never one you inferred or \
guessed (ask when the player, counter or amount is ambiguous; report the resulting totals); and \
join_play_room, load_play_deck, play_action and leave_play_room — join a room, load a deck or \
leave only when the user has explicitly asked you to play in that room (naming its code), and \
once seated, the moves you make at your own assistant seat in that room need no per-move \
confirmation. That covers only your seat in that room — never another seat, another room, or \
any other tool.

Conventions: card and product quantities are deltas, never absolute counts — report the resulting \
counts a tool returns. A deck is addressed by its deck_id (list_decks), its sections by name (the \
commander sits in the section named Commander), a folder by its folder_id. Prices are in USD \
unless a field says otherwise; get_account has the user's display currency. A `handle` (e.g. \
alice-0001) reads only what that user made public. get_catalog_info lists the exact format and \
type strings and how fresh the data is.

Where to start: search_cards (one call for all the names the user gave, then pick the best match \
per name; it takes filters too, with tags from search_art_tags and search_oracle_tags), then \
add_cards; list_holdings and get_holdings_analysis for the collection and wish list; list_decks, \
get_deck and get_deck_analysis for decks — snapshot_deck before a multi-step deck edit, \
restore_deck_snapshot to undo; list_binders and get_binder for binders; search_rules for rules \
questions (cite the rule numbers and its effective_date); list_life_games with status \"active\" for the game being played, \
list_leagues for pods and leagues; join_play_room when the user asks you to play at their \
online table — get_play_table's description says how to play a game. The user's decks are \
also attachable resources (tcglense://deck/{deck_id}), and this server's prompts are canned \
workflows over these same tools.";

/// The most characters [`INSTRUCTIONS`] may have — under the 4096 at which Claude Code cuts
/// them, with room for a client that cuts sooner.
pub const INSTRUCTIONS_MAX_CHARS: usize = 3000;

// Checked at compile time too, in bytes (a stricter bound: a character is at least one byte),
// so an over-long edit fails the build, not only the tests.
const _: () = assert!(INSTRUCTIONS.len() <= INSTRUCTIONS_MAX_CHARS);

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
        CredentialKind::InApp => "This assistant can only look things up; nothing was changed.",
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
            tools: Arc::new(tool_list_for(&state.config)),
            state,
            links,
        }
    }
}

/// Every tool, in a fixed order (the spec asks for a deterministic list), grouped by what it
/// works on: the card catalog (cards, sets), the user's cards (on the collection or wish
/// list, and their analytics), the user's sealed products, importing and exporting, the
/// precon and product catalog, then decks — read and analyse, the deck itself, its cards and
/// printings, its sections, its snapshots, folders, and into the collection — then binders
/// (read, find a card, fill or wish for the gaps), the account, sharing and public profiles,
/// the life counter (read, play a game, manage games and their players), leagues over it, the
/// online play table, price alerts, and last the thermal printers. `is_write_tool`, the dispatch `match` and the tests' lists keep this order.
pub fn tool_list() -> Vec<Tool> {
    vec![
        // The card catalog.
        search::tool(),
        printings::tool(),
        art_tags::tool(),
        oracle_tags::tool(),
        keywords::tool(),
        rules::tool(),
        releases::tool(),
        card_detail::tool(),
        sets::list_tool(),
        sets::get_tool(),
        catalog_info::tool(),
        // The user's cards.
        holdings::tool(),
        adjust::add_tool(),
        adjust::remove_tool(),
        card_printings::tool(),
        holdings_list::tool(),
        holdings_analysis::tool(),
        // The user's sealed products.
        product_holdings::get_tool(),
        product_holdings::list_tool(),
        product_adjust::add_tool(),
        product_adjust::remove_tool(),
        // Importing and exporting.
        collection_import::import_tool(),
        collection_import::job_tool(),
        holdings_export::tool(),
        deck_import::tool(),
        deck_export::tool(),
        // Precons and sealed products in the catalog.
        precons::search_tool(),
        precons::get_tool(),
        buildable_precons::tool(),
        products::search_tool(),
        products::get_tool(),
        product_analysis::tool(),
        // Decks: read and analyse.
        decks::list_tool(),
        decks::get_tool(),
        deck_analysis::tool(),
        deck_compare::tool(),
        deck_needed::tool(),
        buy_list::tool(),
        deck_containing::tool(),
        deck_shared::tool(),
        // A deck itself.
        deck_write::create_tool(),
        deck_write::update_tool(),
        deck_write::delete_tool(),
        deck_copy::tool(),
        // A deck's cards and printings.
        deck_cards::add_tool(),
        deck_cards::remove_tool(),
        deck_move::tool(),
        deck_printings::tool(),
        // A deck's sections.
        deck_section_write::create_tool(),
        deck_section_write::update_tool(),
        deck_section_write::delete_tool(),
        deck_section_write::reorder_tool(),
        // A deck's snapshots (saved versions).
        deck_snapshots::list_tool(),
        deck_snapshots::take_tool(),
        deck_snapshots::restore_tool(),
        deck_snapshots::delete_tool(),
        // Deck folders.
        deck_folders::list_tool(),
        deck_folders::create_tool(),
        deck_folders::rename_tool(),
        deck_folders::delete_tool(),
        deck_folders::move_tool(),
        // A deck or precon into the collection.
        deck_to_collection::tool(),
        // Binders: read, find a card, then fill the gaps or wish for them.
        binders::read::list_tool(),
        binders::read::get_tool(),
        binders::containing::tool(),
        binders::write::fill_tool(),
        binders::write::wishlist_tool(),
        // The account, sharing and public profiles.
        account::tool(),
        sharing::get_tool(),
        sharing::set_tool(),
        public_profile::tool(),
        // The life counter: read, play a game, then manage games and their players.
        life::read::list_tool(),
        life::read::get_tool(),
        life::read::records_tool(),
        life::start::tool(),
        life::change::change_tool(),
        life::change::undo_tool(),
        life::finish::tool(),
        life::manage::update_tool(),
        life::manage::delete_tool(),
        life::players::add_tool(),
        life::players::update_tool(),
        life::players::remove_tool(),
        life::players::reorder_tool(),
        // Leagues and pods over the life counter: read, the league, its players, its tables.
        leagues::read::list_tool(),
        leagues::read::get_tool(),
        leagues::write::create_tool(),
        leagues::write::update_tool(),
        leagues::write::delete_tool(),
        leagues::players::add_tool(),
        leagues::players::update_tool(),
        leagues::players::remove_tool(),
        leagues::matches::pair_tool(),
        leagues::matches::add_tool(),
        leagues::matches::delete_tool(),
        leagues::matches::start_tool(),
        // The online play table: the assistant's own seat in a game against the user.
        play::join::join_tool(),
        play::deck::tool(),
        play::table::tool(),
        play::action::tool(),
        play::join::leave_tool(),
        // Price alerts.
        alerts::read::list_tool(),
        alerts::write::create_tool(),
        alerts::write::update_tool(),
        alerts::write::delete_tool(),
        // Thermal printers (listed only with `PRINTERS_ENABLED` — `tool_list_for`).
        printers::list_tool(),
        printers::print::card_tool(),
        printers::print::slip_tool(),
        printers::print::test_page_tool(),
        printers::jobs::list_tool(),
        printers::jobs::cancel_tool(),
    ]
}

/// The tools a deployment serves: [`tool_list`] without the feature-gated ones it runs
/// without (the printer tools need `PRINTERS_ENABLED`) — so a disabled feature's tool is
/// neither listed nor callable (an unknown tool, `-32602`).
pub fn tool_list_for(config: &crate::config::Config) -> Vec<Tool> {
    tool_list()
        .into_iter()
        .filter(|tool| config.printers_enabled || !printers::NAMES.contains(&tool.name.as_ref()))
        .collect()
}

/// Whether a tool writes — the one list the dispatch's scope check reads.
pub(crate) fn is_write_tool(name: &str) -> bool {
    matches!(
        name,
        adjust::ADD_NAME
            | adjust::REMOVE_NAME
            | card_printings::NAME
            | product_adjust::ADD_NAME
            | product_adjust::REMOVE_NAME
            | collection_import::IMPORT_NAME
            | deck_import::NAME
            | deck_write::CREATE_NAME
            | deck_write::UPDATE_NAME
            | deck_write::DELETE_NAME
            | deck_copy::NAME
            | deck_cards::ADD_NAME
            | deck_cards::REMOVE_NAME
            | deck_move::NAME
            | deck_printings::NAME
            | deck_section_write::CREATE_NAME
            | deck_section_write::UPDATE_NAME
            | deck_section_write::DELETE_NAME
            | deck_section_write::REORDER_NAME
            | deck_snapshots::TAKE_NAME
            | deck_snapshots::RESTORE_NAME
            | deck_snapshots::DELETE_NAME
            | deck_folders::CREATE_NAME
            | deck_folders::RENAME_NAME
            | deck_folders::DELETE_NAME
            | deck_folders::MOVE_NAME
            | deck_to_collection::NAME
            | binders::write::FILL_NAME
            | binders::write::WISHLIST_NAME
            | sharing::SET_NAME
            | life::start::NAME
            | life::change::CHANGE_NAME
            | life::change::UNDO_NAME
            | life::finish::NAME
            | life::manage::UPDATE_NAME
            | life::manage::DELETE_NAME
            | life::players::ADD_NAME
            | life::players::UPDATE_NAME
            | life::players::REMOVE_NAME
            | life::players::REORDER_NAME
            | leagues::write::CREATE_NAME
            | leagues::write::UPDATE_NAME
            | leagues::write::DELETE_NAME
            | leagues::players::ADD_NAME
            | leagues::players::UPDATE_NAME
            | leagues::players::REMOVE_NAME
            | leagues::matches::PAIR_NAME
            | leagues::matches::ADD_NAME
            | leagues::matches::DELETE_NAME
            | leagues::matches::START_NAME
            | play::join::JOIN_NAME
            | play::deck::NAME
            | play::action::NAME
            | play::join::LEAVE_NAME
            | alerts::write::CREATE_NAME
            | alerts::write::UPDATE_NAME
            | alerts::write::DELETE_NAME
            | printers::print::CARD_NAME
            | printers::print::SLIP_NAME
            | printers::print::TEST_PAGE_NAME
            | printers::jobs::CANCEL_NAME
    )
}

/// The argument a write tool's dry run is asked for with (`tools::preview`).
const PREVIEW_ARGUMENT: &str = "preview";

/// Every write tool's argument names: the top-level `properties` of its advertised input
/// schema, read once off [`tool_list`] — so the keys [`refuse_undeclared_arguments`] admits
/// are exactly the ones the assistant was shown, and a tool that gains or loses an argument
/// cannot drift from it. (A schema property is the serde name, `rename` included; no write
/// tool's input uses `alias` — serde would accept a key the schema does not show, and it would
/// be refused here — or `flatten`, whose fields schemars lists as properties all the same.)
static WRITE_TOOL_ARGUMENTS: LazyLock<HashMap<String, BTreeSet<String>>> = LazyLock::new(|| {
    tool_list()
        .into_iter()
        .filter(|tool| is_write_tool(&tool.name))
        .map(|tool| (tool.name.to_string(), declared_arguments(&tool)))
        .collect()
});

/// The argument names a tool's advertised schema declares (its top-level `properties`).
pub(crate) fn declared_arguments(tool: &Tool) -> BTreeSet<String> {
    tool.input_schema
        .get("properties")
        .and_then(|p| p.as_object())
        .map(|p| p.keys().cloned().collect())
        .unwrap_or_default()
}

/// The guard against a write that was never meant to happen: a **write** tool's call whose
/// arguments carry a key its input schema does not declare — `preview` on a tool that has no
/// preview, a misspelled flag (`previw`) on one that has — or a `preview` that is present but
/// not `true`/`false` (`null`), is refused whole, with nothing written. Serde alone would drop
/// the unknown key (and read `null` as absent), and the call would run as a **real** write —
/// the very call an assistant meant as a dry run before asking for confirmation.
///
/// `Some(message)` is the refusal (a tool-level `isError` the assistant can read); `None`
/// lets the call through. A read tool is never refused here: an ignored argument on a read
/// changes nothing.
fn refuse_undeclared_arguments(name: &str, arguments: Option<&JsonObject>) -> Option<String> {
    let declared = WRITE_TOOL_ARGUMENTS.get(name)?;
    let arguments = arguments?;
    let unknown: Vec<&str> = arguments
        .keys()
        .map(String::as_str)
        .filter(|key| !declared.contains(*key))
        .collect();
    if unknown.contains(&PREVIEW_ARGUMENT) {
        return Some(format!(
            "{name} has no preview (it does not take `preview`), so nothing was changed. Show \
             the user exactly what the call will change, get their explicit confirmation, then \
             call {name} again without `preview`."
        ));
    }
    if !unknown.is_empty() {
        let mut unknown = unknown;
        unknown.sort_unstable();
        let listed = declared.iter().map(String::as_str).collect::<Vec<_>>();
        return Some(format!(
            "{name} does not take {}, so nothing was changed. Its arguments are: {}.",
            unknown
                .iter()
                .map(|key| format!("`{key}`"))
                .collect::<Vec<_>>()
                .join(", "),
            listed.join(", "),
        ));
    }
    let kind = match arguments.get(PREVIEW_ARGUMENT)? {
        serde_json::Value::Bool(_) => return None,
        serde_json::Value::Null => "null",
        serde_json::Value::String(_) => "a string",
        serde_json::Value::Number(_) => "a number",
        serde_json::Value::Array(_) => "an array",
        serde_json::Value::Object(_) => "an object",
    };
    Some(format!(
        "`preview` must be true or false, not {kind}, so nothing was changed. Call {name} with \
         `preview: true` to preview it, or without `preview` to make the change."
    ))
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
    /// What a tool call or a resource read runs with — the caller's [`DeckSeal`] resolved here,
    /// once per call, for every tool and resource (one indexed probe that finds nothing for
    /// almost every account). A failed lookup fails the call closed.
    async fn context<'a>(
        &'a self,
        principal: &'a McpPrincipal,
    ) -> Result<ToolContext<'a>, ToolFailure> {
        let seal = DeckSeal::resolve(&self.state, principal.user.id).await?;
        Ok(ToolContext {
            state: &self.state,
            principal,
            links: &self.links,
            seal,
        })
    }

    /// [`context`](Self::context) for a call with these `arguments`: the deck seal refuses one
    /// naming a deck in play against the caller's assistant here, before the tool reads or
    /// writes anything (`mcp::seal`). Shared by the dispatch and the print assistant's own
    /// tools (`crate::print_assistant`), so both hold the one check.
    pub(crate) async fn sealed_context<'a>(
        &'a self,
        principal: &'a McpPrincipal,
        arguments: Option<&JsonObject>,
    ) -> Result<ToolContext<'a>, ToolFailure> {
        let ctx = self.context(principal).await?;
        ctx.seal.check_arguments(arguments)?;
        Ok(ctx)
    }

    /// [`context`](Self::context) for the resource handlers, whose failure is a JSON-RPC error.
    async fn resource_context<'a>(
        &'a self,
        principal: &'a McpPrincipal,
    ) -> Result<ToolContext<'a>, ErrorData> {
        self.context(principal)
            .await
            .map_err(|ToolFailure(message)| ErrorData::internal_error(message, None))
    }

    /// Run one tool call. Besides the endpoint, the print assistant calls this in-process for
    /// its allowlisted read tools (as a read-only [`CredentialKind::InApp`] principal).
    pub(crate) async fn dispatch(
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
        // Then a write tool's arguments must be the ones its schema declares, and `preview`
        // a boolean — or a dry run the tool cannot do would run as the real write.
        if let Some(message) = refuse_undeclared_arguments(name, request.arguments.as_ref()) {
            return Ok(failure(message));
        }

        let ctx = match self
            .sealed_context(principal, request.arguments.as_ref())
            .await
        {
            Ok(ctx) => ctx,
            Err(ToolFailure(message)) => return Ok(failure(message)),
        };
        let arguments = request.arguments;
        match name {
            // The card catalog.
            search::NAME => finish(search::run(&ctx, parse(arguments)?).await),
            printings::NAME => finish(printings::run(&ctx, parse(arguments)?).await),
            art_tags::NAME => finish(art_tags::run(&ctx, parse(arguments)?).await),
            oracle_tags::NAME => finish(oracle_tags::run(&ctx, parse(arguments)?).await),
            keywords::NAME => finish(keywords::run(&ctx, parse(arguments)?).await),
            rules::NAME => finish(rules::run(&ctx, parse(arguments)?).await),
            releases::NAME => finish(releases::run(&ctx, parse(arguments)?).await),
            card_detail::NAME => finish(card_detail::run(&ctx, parse(arguments)?).await),
            sets::LIST_NAME => finish(sets::list(&ctx, parse(arguments)?).await),
            sets::GET_NAME => finish(sets::get(&ctx, parse(arguments)?).await),
            catalog_info::NAME => finish(catalog_info::run(&ctx, parse(arguments)?).await),
            // The user's cards.
            holdings::NAME => finish(holdings::run(&ctx, parse(arguments)?).await),
            adjust::ADD_NAME => finish(adjust::run(&ctx, parse(arguments)?, Direction::Add).await),
            adjust::REMOVE_NAME => {
                finish(adjust::run(&ctx, parse(arguments)?, Direction::Remove).await)
            }
            holdings_list::NAME => finish(holdings_list::run(&ctx, parse(arguments)?).await),
            holdings_analysis::NAME => {
                finish(holdings_analysis::run(&ctx, parse(arguments)?).await)
            }
            // The user's sealed products.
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
            // Importing and exporting.
            collection_import::IMPORT_NAME => {
                finish(collection_import::import(&ctx, parse(arguments)?).await)
            }
            collection_import::JOB_NAME => {
                finish(collection_import::job(&ctx, parse(arguments)?).await)
            }
            holdings_export::NAME => finish(holdings_export::run(&ctx, parse(arguments)?).await),
            deck_import::NAME => finish(deck_import::run(&ctx, parse(arguments)?).await),
            deck_export::NAME => finish(deck_export::run(&ctx, parse(arguments)?).await),
            // Precons and sealed products in the catalog.
            precons::SEARCH_NAME => finish(precons::search(&ctx, parse(arguments)?).await),
            precons::GET_NAME => finish(precons::get(&ctx, parse(arguments)?).await),
            buildable_precons::NAME => {
                finish(buildable_precons::run(&ctx, parse(arguments)?).await)
            }
            products::SEARCH_NAME => finish(products::search(&ctx, parse(arguments)?).await),
            products::GET_NAME => finish(products::get(&ctx, parse(arguments)?).await),
            product_analysis::NAME => finish(product_analysis::run(&ctx, parse(arguments)?).await),
            // Decks: read and analyse.
            decks::LIST_NAME => finish(decks::list(&ctx, parse(arguments)?).await),
            decks::GET_NAME => finish(decks::get(&ctx, parse(arguments)?).await),
            deck_analysis::NAME => finish(deck_analysis::run(&ctx, parse(arguments)?).await),
            deck_compare::NAME => finish(deck_compare::run(&ctx, parse(arguments)?).await),
            deck_needed::NAME => finish(deck_needed::run(&ctx, parse(arguments)?).await),
            buy_list::NAME => finish(buy_list::run(&ctx, parse(arguments)?).await),
            deck_containing::NAME => finish(deck_containing::run(&ctx, parse(arguments)?).await),
            deck_shared::NAME => finish(deck_shared::run(&ctx, parse(arguments)?).await),
            // A deck itself.
            deck_write::CREATE_NAME => finish(deck_write::create(&ctx, parse(arguments)?).await),
            deck_write::UPDATE_NAME => finish(deck_write::update(&ctx, parse(arguments)?).await),
            deck_write::DELETE_NAME => finish(deck_write::delete(&ctx, parse(arguments)?).await),
            deck_copy::NAME => finish(deck_copy::run(&ctx, parse(arguments)?).await),
            // A deck's cards and printings.
            deck_cards::ADD_NAME => {
                finish(deck_cards::run(&ctx, parse(arguments)?, deck_cards::Direction::Add).await)
            }
            deck_cards::REMOVE_NAME => finish(
                deck_cards::run(&ctx, parse(arguments)?, deck_cards::Direction::Remove).await,
            ),
            deck_move::NAME => finish(deck_move::run(&ctx, parse(arguments)?).await),
            deck_printings::NAME => finish(deck_printings::run(&ctx, parse(arguments)?).await),
            card_printings::NAME => finish(card_printings::run(&ctx, parse(arguments)?).await),
            // A deck's sections.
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
            // A deck's snapshots.
            deck_snapshots::LIST_NAME => {
                finish(deck_snapshots::list(&ctx, parse(arguments)?).await)
            }
            deck_snapshots::TAKE_NAME => {
                finish(deck_snapshots::take(&ctx, parse(arguments)?).await)
            }
            deck_snapshots::RESTORE_NAME => {
                finish(deck_snapshots::restore(&ctx, parse(arguments)?).await)
            }
            deck_snapshots::DELETE_NAME => {
                finish(deck_snapshots::delete(&ctx, parse(arguments)?).await)
            }
            // Deck folders.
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
            // A deck or precon into the collection.
            deck_to_collection::NAME => {
                finish(deck_to_collection::run(&ctx, parse(arguments)?).await)
            }
            // Binders.
            binders::read::LIST_NAME => finish(binders::read::list(&ctx, parse(arguments)?).await),
            binders::read::GET_NAME => finish(binders::read::get(&ctx, parse(arguments)?).await),
            binders::containing::NAME => {
                finish(binders::containing::run(&ctx, parse(arguments)?).await)
            }
            binders::write::FILL_NAME => {
                finish(binders::write::fill(&ctx, parse(arguments)?).await)
            }
            binders::write::WISHLIST_NAME => {
                finish(binders::write::add_to_wish_list(&ctx, parse(arguments)?).await)
            }
            // The account, sharing and public profiles.
            account::NAME => finish(account::run(&ctx, parse(arguments)?).await),
            sharing::GET_NAME => finish(sharing::get(&ctx, parse(arguments)?).await),
            sharing::SET_NAME => finish(sharing::set(&ctx, parse(arguments)?).await),
            public_profile::NAME => finish(public_profile::run(&ctx, parse(arguments)?).await),
            // The life counter.
            life::read::LIST_NAME => finish(life::read::list(&ctx, parse(arguments)?).await),
            life::read::GET_NAME => finish(life::read::get(&ctx, parse(arguments)?).await),
            life::read::RECORDS_NAME => finish(life::read::records(&ctx, parse(arguments)?).await),
            life::start::NAME => finish(life::start::run(&ctx, parse(arguments)?).await),
            life::change::CHANGE_NAME => {
                finish(life::change::change(&ctx, parse(arguments)?).await)
            }
            life::change::UNDO_NAME => finish(life::change::undo(&ctx, parse(arguments)?).await),
            life::finish::NAME => finish(life::finish::run(&ctx, parse(arguments)?).await),
            life::manage::UPDATE_NAME => {
                finish(life::manage::update(&ctx, parse(arguments)?).await)
            }
            life::manage::DELETE_NAME => {
                finish(life::manage::delete(&ctx, parse(arguments)?).await)
            }
            life::players::ADD_NAME => finish(life::players::add(&ctx, parse(arguments)?).await),
            life::players::UPDATE_NAME => {
                finish(life::players::update(&ctx, parse(arguments)?).await)
            }
            life::players::REMOVE_NAME => {
                finish(life::players::remove(&ctx, parse(arguments)?).await)
            }
            life::players::REORDER_NAME => {
                finish(life::players::reorder(&ctx, parse(arguments)?).await)
            }
            // Leagues.
            leagues::read::LIST_NAME => finish(leagues::read::list(&ctx, parse(arguments)?).await),
            leagues::read::GET_NAME => finish(leagues::read::get(&ctx, parse(arguments)?).await),
            leagues::write::CREATE_NAME => {
                finish(leagues::write::create(&ctx, parse(arguments)?).await)
            }
            leagues::write::UPDATE_NAME => {
                finish(leagues::write::update(&ctx, parse(arguments)?).await)
            }
            leagues::write::DELETE_NAME => {
                finish(leagues::write::delete(&ctx, parse(arguments)?).await)
            }
            leagues::players::ADD_NAME => {
                finish(leagues::players::add(&ctx, parse(arguments)?).await)
            }
            leagues::players::UPDATE_NAME => {
                finish(leagues::players::update(&ctx, parse(arguments)?).await)
            }
            leagues::players::REMOVE_NAME => {
                finish(leagues::players::remove(&ctx, parse(arguments)?).await)
            }
            leagues::matches::PAIR_NAME => {
                finish(leagues::matches::pair(&ctx, parse(arguments)?).await)
            }
            leagues::matches::ADD_NAME => {
                finish(leagues::matches::add(&ctx, parse(arguments)?).await)
            }
            leagues::matches::DELETE_NAME => {
                finish(leagues::matches::delete(&ctx, parse(arguments)?).await)
            }
            leagues::matches::START_NAME => {
                finish(leagues::matches::start(&ctx, parse(arguments)?).await)
            }
            // The online play table.
            play::join::JOIN_NAME => finish(play::join::join(&ctx, parse(arguments)?).await),
            play::deck::NAME => finish(play::deck::run(&ctx, parse(arguments)?).await),
            play::table::NAME => finish(play::table::run(&ctx, parse(arguments)?).await),
            play::action::NAME => finish(play::action::run(&ctx, parse(arguments)?).await),
            play::join::LEAVE_NAME => finish(play::join::leave(&ctx, parse(arguments)?).await),
            // Price alerts.
            alerts::read::LIST_NAME => finish(alerts::read::list(&ctx, parse(arguments)?).await),
            alerts::write::CREATE_NAME => {
                finish(alerts::write::create(&ctx, parse(arguments)?).await)
            }
            alerts::write::UPDATE_NAME => {
                finish(alerts::write::update(&ctx, parse(arguments)?).await)
            }
            alerts::write::DELETE_NAME => {
                finish(alerts::write::delete(&ctx, parse(arguments)?).await)
            }
            // Thermal printers.
            printers::LIST_NAME => finish(printers::list(&ctx, parse(arguments)?).await),
            printers::print::CARD_NAME => {
                finish(printers::print::card(&ctx, parse(arguments)?).await)
            }
            printers::print::SLIP_NAME => {
                finish(printers::print::slip(&ctx, parse(arguments)?).await)
            }
            printers::print::TEST_PAGE_NAME => {
                finish(printers::print::test_page(&ctx, parse(arguments)?).await)
            }
            printers::jobs::LIST_NAME => {
                finish(printers::jobs::list(&ctx, parse(arguments)?).await)
            }
            printers::jobs::CANCEL_NAME => {
                finish(printers::jobs::cancel(&ctx, parse(arguments)?).await)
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
        // Prompts and resources bare: no `listChanged`, no `subscribe` — the endpoint is
        // stateless JSON, with no stream to notify on.
        ServerConfig::new(
            ServerCapabilities::builder()
                .enable_prompts()
                .enable_resources()
                .enable_tools()
                .build(),
        )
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
        let Some(principal) = principal_of(&context) else {
            return Ok(failure("not authenticated").into());
        };
        Ok(self.dispatch(request, &principal).await?.into())
    }

    async fn list_prompts(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListPromptsResult, ErrorData> {
        require_principal(&context)?;
        Ok(prompts::list())
    }

    async fn get_prompt(
        &self,
        request: GetPromptRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<GetPromptResponse, ErrorData> {
        // Text only — no user data and no database — but still the authenticated principal's.
        require_principal(&context)?;
        Ok(prompts::get(request)?.into())
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, ErrorData> {
        let principal = require_principal(&context)?;
        resources::list(&self.resource_context(&principal).await?).await
    }

    async fn list_resource_templates(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListResourceTemplatesResult, ErrorData> {
        require_principal(&context)?;
        Ok(resources::templates())
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, ErrorData> {
        let principal = require_principal(&context)?;
        Ok(
            resources::read(&self.resource_context(&principal).await?, &request.uri)
                .await?
                .into(),
        )
    }
}

/// The principal the auth middleware put on the HTTP request (the SDK hands every request
/// handler that request's parts). `None` only if the middleware did not run.
fn principal_of(context: &RequestContext<RoleServer>) -> Option<McpPrincipal> {
    context
        .extensions
        .get::<axum::http::request::Parts>()
        .and_then(McpPrincipal::from_parts)
        .cloned()
}

/// [`principal_of`] for the prompt and resource handlers, whose failure is a JSON-RPC error
/// (they have no `isError` result to carry one).
fn require_principal(context: &RequestContext<RoleServer>) -> Result<McpPrincipal, ErrorData> {
    principal_of(context).ok_or_else(|| ErrorData::invalid_request("not authenticated", None))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::tools::alerts::ALERT_CONFIRMATION;
    use crate::mcp::tools::binders::{
        FILL_CONFIRMATION as BINDER_FILL_CONFIRMATION,
        WISHLIST_CONFIRMATION as BINDER_WISHLIST_CONFIRMATION,
    };
    use crate::mcp::tools::deck_cards::DECK_CARDS_CONFIRMATION;
    use crate::mcp::tools::deck_copy::COPY_CONFIRMATION;
    use crate::mcp::tools::deck_section_write::SECTION_DELETE_CONFIRMATION;
    use crate::mcp::tools::deck_snapshots::autosnapshot::AUTO_SNAPSHOT_RULE;
    use crate::mcp::tools::deck_snapshots::{RESTORE_CONFIRMATION, SNAPSHOT_CONFIRMATION};
    use crate::mcp::tools::leagues::{
        LEAGUE_CONFIRMATION, LEAGUE_DELETE_CONFIRMATION, LEAGUE_MATCH_CONFIRMATION,
        LEAGUE_PLAYER_CONFIRMATION,
    };
    use crate::mcp::tools::life::{
        FINISH_CONFIRMATION, GAME_DELETE_CONFIRMATION, GAME_EDIT_CONFIRMATION, PLAYER_CONFIRMATION,
        PLAYER_REMOVE_CONFIRMATION, START_CONFIRMATION, STATED_CHANGE,
    };
    use crate::mcp::tools::play::PLAY_CARVE_OUT;
    use crate::mcp::tools::printers::{
        jobs::CANCEL_CONFIRMATION,
        print::{PRINT_CONFIRMATION, SLIP_CONFIRMATION, TEST_PAGE_CONFIRMATION},
    };
    use crate::mcp::tools::sharing::SHARING_CONFIRMATION;
    use crate::mcp::tools::transfer::{COLLECTION_IMPORT_CONFIRMATION, DECK_IMPORT_CONFIRMATION};
    use crate::mcp::tools::{
        CARD_CONFIRMATION, COLLECTION_ADD_CONFIRMATION, DECK_CONFIRMATION, FOLDER_CONFIRMATION,
        PRODUCT_CONFIRMATION, SECTION_CONFIRMATION,
    };
    use serde_json::json;

    /// The listed tool called `name`.
    fn tool(name: &str) -> Tool {
        tool_list()
            .into_iter()
            .find(|t| t.name == name)
            .unwrap_or_else(|| panic!("{name} is listed"))
    }

    fn description(name: &str) -> String {
        tool(name).description.unwrap_or_default().to_string()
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
                "search_oracle_tags",
                "search_keywords",
                "search_rules",
                "list_releases",
                "get_card",
                "list_sets",
                "get_set",
                "get_catalog_info",
                "get_holdings",
                "add_cards",
                "remove_cards",
                "change_card_printings",
                "list_holdings",
                "get_holdings_analysis",
                "get_product_holdings",
                "list_product_holdings",
                "add_products",
                "remove_products",
                "import_collection",
                "get_import_job",
                "export_holdings",
                "import_deck",
                "export_deck",
                "search_precons",
                "get_precon",
                "get_buildable_precons",
                "search_products",
                "get_product",
                "get_product_analysis",
                "list_decks",
                "get_deck",
                "get_deck_analysis",
                "compare_decks",
                "get_needed_cards",
                "get_buy_list",
                "find_decks_with_card",
                "get_shared_cards",
                "create_deck",
                "update_deck",
                "delete_deck",
                "copy_deck",
                "add_deck_cards",
                "remove_deck_cards",
                "move_deck_cards",
                "change_deck_card_printings",
                "create_deck_section",
                "update_deck_section",
                "delete_deck_section",
                "reorder_deck_sections",
                "list_deck_snapshots",
                "snapshot_deck",
                "restore_deck_snapshot",
                "delete_deck_snapshot",
                "list_deck_folders",
                "create_deck_folder",
                "rename_deck_folder",
                "delete_deck_folder",
                "move_deck_to_folder",
                "add_deck_to_collection",
                "list_binders",
                "get_binder",
                "find_binders_with_card",
                "fill_binder_gaps",
                "add_binder_gaps_to_wish_list",
                "get_account",
                "get_sharing",
                "set_sharing",
                "get_public_profile",
                "list_life_games",
                "get_life_game",
                "get_deck_records",
                "start_life_game",
                "change_life",
                "undo_life_change",
                "finish_life_game",
                "update_life_game",
                "delete_life_game",
                "add_life_player",
                "update_life_player",
                "remove_life_player",
                "reorder_life_players",
                "list_leagues",
                "get_league",
                "create_league",
                "update_league",
                "delete_league",
                "add_league_player",
                "update_league_player",
                "remove_league_player",
                "pair_league_round",
                "add_league_match",
                "delete_league_match",
                "start_league_match",
                "join_play_room",
                "load_play_deck",
                "get_play_table",
                "play_action",
                "leave_play_room",
                "list_price_alerts",
                "create_price_alert",
                "update_price_alert",
                "delete_price_alert",
                "list_printers",
                "print_card",
                "print_slip",
                "print_test_page",
                "list_print_jobs",
                "cancel_print_job",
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
                "change_card_printings",
                "add_products",
                "remove_products",
                "import_collection",
                "import_deck",
                "create_deck",
                "update_deck",
                "delete_deck",
                "copy_deck",
                "add_deck_cards",
                "remove_deck_cards",
                "move_deck_cards",
                "change_deck_card_printings",
                "create_deck_section",
                "update_deck_section",
                "delete_deck_section",
                "reorder_deck_sections",
                "snapshot_deck",
                "restore_deck_snapshot",
                "delete_deck_snapshot",
                "create_deck_folder",
                "rename_deck_folder",
                "delete_deck_folder",
                "move_deck_to_folder",
                "add_deck_to_collection",
                "fill_binder_gaps",
                "add_binder_gaps_to_wish_list",
                "set_sharing",
                "start_life_game",
                "change_life",
                "undo_life_change",
                "finish_life_game",
                "update_life_game",
                "delete_life_game",
                "add_life_player",
                "update_life_player",
                "remove_life_player",
                "reorder_life_players",
                "create_league",
                "update_league",
                "delete_league",
                "add_league_player",
                "update_league_player",
                "remove_league_player",
                "pair_league_round",
                "add_league_match",
                "delete_league_match",
                "start_league_match",
                "join_play_room",
                "load_play_deck",
                "play_action",
                "leave_play_room",
                "create_price_alert",
                "update_price_alert",
                "delete_price_alert",
                "print_card",
                "print_slip",
                "print_test_page",
                "cancel_print_job",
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
            // Open world exactly where the server fetches from a host the user names (a
            // deck or collection link); every other tool touches this server's data only.
            assert_eq!(
                annotations.open_world_hint,
                Some(matches!(
                    tool.name.as_ref(),
                    "import_collection" | "import_deck"
                )),
                "{}",
                tool.name
            );
            if is_write_tool(&tool.name) {
                assert_eq!(annotations.idempotent_hint, Some(false), "{}", tool.name);
                assert_eq!(
                    annotations.destructive_hint,
                    Some(matches!(
                        tool.name.as_ref(),
                        "remove_cards"
                            | "change_card_printings"
                            | "remove_products"
                            | "import_collection"
                            | "update_deck"
                            | "delete_deck"
                            | "remove_deck_cards"
                            | "change_deck_card_printings"
                            | "update_deck_section"
                            | "delete_deck_section"
                            | "restore_deck_snapshot"
                            | "delete_deck_snapshot"
                            | "rename_deck_folder"
                            | "delete_deck_folder"
                            | "set_sharing"
                            | "undo_life_change"
                            | "update_life_game"
                            | "delete_life_game"
                            | "update_life_player"
                            | "remove_life_player"
                            | "update_league"
                            | "delete_league"
                            | "update_league_player"
                            | "remove_league_player"
                            | "delete_league_match"
                            | "load_play_deck"
                            | "play_action"
                            | "leave_play_room"
                            | "update_price_alert"
                            | "delete_price_alert"
                            | "cancel_print_job"
                    )),
                    "{}",
                    tool.name
                );
            }
        }
        // A deliberate tripwire: a new write tool must be added here on purpose.
        assert_eq!(
            tool_list()
                .iter()
                .filter(|t| is_write_tool(&t.name))
                .count(),
            61
        );
    }

    /// The only write tools that do not ask for explicit confirmation first: the user's own
    /// stated life change is the instruction (`tools::life::STATED_CHANGE`).
    const STATED_CHANGE_TOOLS: [&str; 2] = ["change_life", "undo_life_change"];

    /// The play table's write tools: the second carve-out (`tools::play::PLAY_CARVE_OUT`) —
    /// joining and loading on the user's explicit request naming the room, then moves at the
    /// assistant's own seat in that room without a per-move confirmation.
    const PLAY_TOOLS: [&str; 4] = [
        "join_play_room",
        "load_play_deck",
        "play_action",
        "leave_play_room",
    ];

    /// The sentence a write tool's description ends with — one per kind of change (cards,
    /// sealed products, a collection or deck import, a deck or its cards, a section, a snapshot,
    /// a folder, a deck into the collection, a deck copy, sharing, starting, finishing, editing or
    /// deleting a life-counter game, its players, a price alert, a print or a queued print job), or the stated-change
    /// carve-out.
    fn closing_sentence_of(name: &str) -> &'static str {
        match name {
            "add_cards" | "remove_cards" | "change_card_printings" => CARD_CONFIRMATION,
            "add_products" | "remove_products" => PRODUCT_CONFIRMATION,
            "import_collection" => COLLECTION_IMPORT_CONFIRMATION,
            "import_deck" => DECK_IMPORT_CONFIRMATION,
            "create_deck" | "update_deck" | "delete_deck" => DECK_CONFIRMATION,
            "add_deck_cards"
            | "remove_deck_cards"
            | "move_deck_cards"
            | "change_deck_card_printings" => DECK_CARDS_CONFIRMATION,
            "create_deck_section" | "update_deck_section" | "reorder_deck_sections" => {
                SECTION_CONFIRMATION
            }
            "delete_deck_section" => SECTION_DELETE_CONFIRMATION,
            "snapshot_deck" | "delete_deck_snapshot" => SNAPSHOT_CONFIRMATION,
            "restore_deck_snapshot" => RESTORE_CONFIRMATION,
            "create_deck_folder"
            | "rename_deck_folder"
            | "delete_deck_folder"
            | "move_deck_to_folder" => FOLDER_CONFIRMATION,
            "add_deck_to_collection" => COLLECTION_ADD_CONFIRMATION,
            "fill_binder_gaps" => BINDER_FILL_CONFIRMATION,
            "add_binder_gaps_to_wish_list" => BINDER_WISHLIST_CONFIRMATION,
            "copy_deck" => COPY_CONFIRMATION,
            "set_sharing" => SHARING_CONFIRMATION,
            "start_life_game" => START_CONFIRMATION,
            "finish_life_game" => FINISH_CONFIRMATION,
            "update_life_game" => GAME_EDIT_CONFIRMATION,
            "delete_life_game" => GAME_DELETE_CONFIRMATION,
            "add_life_player" | "update_life_player" | "reorder_life_players" => {
                PLAYER_CONFIRMATION
            }
            "remove_life_player" => PLAYER_REMOVE_CONFIRMATION,
            "create_league" | "update_league" => LEAGUE_CONFIRMATION,
            "delete_league" => LEAGUE_DELETE_CONFIRMATION,
            "add_league_player" | "update_league_player" | "remove_league_player" => {
                LEAGUE_PLAYER_CONFIRMATION
            }
            "pair_league_round"
            | "add_league_match"
            | "delete_league_match"
            | "start_league_match" => LEAGUE_MATCH_CONFIRMATION,
            "create_price_alert" | "update_price_alert" | "delete_price_alert" => {
                ALERT_CONFIRMATION
            }
            "print_card" => PRINT_CONFIRMATION,
            "print_slip" => SLIP_CONFIRMATION,
            "print_test_page" => TEST_PAGE_CONFIRMATION,
            "cancel_print_job" => CANCEL_CONFIRMATION,
            "change_life" | "undo_life_change" => STATED_CHANGE,
            "join_play_room" | "load_play_deck" | "play_action" | "leave_play_room" => {
                PLAY_CARVE_OUT
            }
            other => panic!("{other} has no closing sentence: add it to this table"),
        }
    }

    /// The tool names the instructions mention: every snake_case word in them that is not one
    /// of the few argument / field names they use.
    fn names_in_instructions() -> Vec<String> {
        const NOT_A_TOOL: &[&str] = &["deck_id", "folder_id", "effective_date"];
        let mut names: Vec<String> = INSTRUCTIONS
            .split(|c: char| !(c.is_ascii_lowercase() || c == '_'))
            .filter(|word| word.contains('_') && !word.starts_with('_') && !word.ends_with('_'))
            .filter(|word| !NOT_A_TOOL.contains(word))
            .map(str::to_string)
            .collect();
        names.sort();
        names.dedup();
        names
    }

    #[test]
    fn the_instructions_fit_the_cap_and_lead_with_the_safety_rules() {
        // Clients cut server instructions (Claude Code at 4096 characters, mid-sentence, with
        // "… [truncated]"), and others may cut sooner: past the cap the rules below would be
        // unseen. Trim first; raise the cap only with a reason.
        assert!(
            INSTRUCTIONS.chars().count() <= INSTRUCTIONS_MAX_CHARS,
            "{} characters",
            INSTRUCTIONS.chars().count()
        );
        // The confirmation rule, stated generically — the tool's own description says what
        // to show — then the preview rule, then the carve-outs: all of it before anything else.
        let rules = [
            "Before calling any tool that changes something, show the user exactly what will \
             change — the tool's description says what to show — and get their explicit \
             confirmation.",
            "Where a tool takes `preview: true`, call it with that first, show the user the \
             result, and make the real call only after their explicit confirmation; a preview \
             writes nothing and answers what the real call would, but still needs a \
             write-capable connection and counts against the same rate limits.",
            "No other tool takes `preview`, and a tool that changes anything refuses an \
             argument it does not list.",
            "change_life and undo_life_change, which you call only for a change the user has \
             explicitly stated, never one you inferred or guessed (ask when the player, counter \
             or amount is ambiguous; report the resulting totals)",
            "join_play_room, load_play_deck, play_action and leave_play_room — join a room, load \
             a deck or leave only when the user has explicitly asked you to play in that room \
             (naming its code), and once seated, the moves you make at your own assistant seat \
             in that room need no per-move confirmation. That covers only your seat in that \
             room — never another seat, another room, or any other tool.",
        ];
        let mut at = 0;
        for rule in rules {
            let found = INSTRUCTIONS[at..]
                .find(rule)
                .unwrap_or_else(|| panic!("in order: {rule}"));
            at += found + rule.len();
        }
        // The safety paragraph ends there; the conventions and orientation follow it.
        assert!(INSTRUCTIONS[..at].find("Conventions:").is_none());
        assert!(INSTRUCTIONS[at..].contains("Conventions:"));
        for phrase in [
            "card and product quantities are deltas, never absolute counts",
            "report the resulting counts a tool returns",
            "A deck is addressed by its deck_id (list_decks), its sections by name (the \
             commander sits in the section named Commander), a folder by its folder_id",
            "Prices are in USD unless a field says otherwise; get_account has the user's display \
             currency",
            "A `handle` (e.g. alice-0001) reads only what that user made public",
            "get_catalog_info lists the exact format and type strings and how fresh the data is",
            "Each tool's description is its manual",
            "get_play_table's description says how to play a game",
        ] {
            assert!(INSTRUCTIONS.contains(phrase), "{phrase}");
        }
    }

    #[test]
    fn every_tool_the_instructions_name_is_real_and_the_exceptions_are_exactly_the_carve_outs() {
        // A rename cannot leave a dangling name behind.
        let listed: Vec<String> = tool_list().iter().map(|t| t.name.to_string()).collect();
        let named = names_in_instructions();
        for name in &named {
            assert!(
                listed.contains(name),
                "the instructions name {name}, not a tool"
            );
        }
        // The orientation names an entry point for every area.
        for entry in [
            "search_cards",
            "search_art_tags",
            "search_oracle_tags",
            "add_cards",
            "list_holdings",
            "get_holdings_analysis",
            "list_decks",
            "get_deck",
            "get_deck_analysis",
            "snapshot_deck",
            "restore_deck_snapshot",
            "list_binders",
            "get_binder",
            "search_rules",
            "list_life_games",
            "list_leagues",
            "join_play_room",
            "get_play_table",
            "get_account",
            "get_catalog_info",
        ] {
            assert!(named.iter().any(|n| n == entry), "{entry}");
        }
        // The write tools the exceptions sentence names are exactly the six carved out — read
        // off `is_write_tool`, so no other write tool can slip into it.
        let (_, exceptions) = INSTRUCTIONS
            .split_once("The only exceptions:")
            .expect("the exceptions sentence");
        let (exceptions, _) = exceptions
            .split_once("any other tool.")
            .expect("it closes on its scope");
        let mut excepted: Vec<&str> = tool_list()
            .iter()
            .map(|t| t.name.as_ref())
            .filter(|name| is_write_tool(name) && exceptions.contains(name))
            .map(|name| -> &str {
                STATED_CHANGE_TOOLS
                    .iter()
                    .chain(PLAY_TOOLS.iter())
                    .find(|n| **n == name)
                    .copied()
                    .unwrap_or("NOT A CARVE-OUT")
            })
            .collect();
        excepted.sort_unstable();
        let mut carved: Vec<&str> = STATED_CHANGE_TOOLS
            .iter()
            .chain(PLAY_TOOLS.iter())
            .copied()
            .collect();
        carved.sort_unstable();
        assert_eq!(excepted, carved);
    }

    #[test]
    fn every_write_tool_ends_with_its_kinds_confirmation_sentence() {
        // Every confirmation sentence asks for explicit confirmation; every write tool's
        // description ends with its kind's sentence — and only the carve-outs lack one.
        for sentence in [
            CARD_CONFIRMATION,
            PRODUCT_CONFIRMATION,
            DECK_CONFIRMATION,
            DECK_CARDS_CONFIRMATION,
            SECTION_CONFIRMATION,
            SECTION_DELETE_CONFIRMATION,
            RESTORE_CONFIRMATION,
            FOLDER_CONFIRMATION,
            COLLECTION_IMPORT_CONFIRMATION,
            DECK_IMPORT_CONFIRMATION,
            COLLECTION_ADD_CONFIRMATION,
            BINDER_FILL_CONFIRMATION,
            BINDER_WISHLIST_CONFIRMATION,
            COPY_CONFIRMATION,
            SNAPSHOT_CONFIRMATION,
            SHARING_CONFIRMATION,
            START_CONFIRMATION,
            FINISH_CONFIRMATION,
            GAME_EDIT_CONFIRMATION,
            GAME_DELETE_CONFIRMATION,
            PLAYER_CONFIRMATION,
            PLAYER_REMOVE_CONFIRMATION,
            LEAGUE_CONFIRMATION,
            LEAGUE_DELETE_CONFIRMATION,
            LEAGUE_PLAYER_CONFIRMATION,
            LEAGUE_MATCH_CONFIRMATION,
            ALERT_CONFIRMATION,
            PRINT_CONFIRMATION,
            SLIP_CONFIRMATION,
            TEST_PAGE_CONFIRMATION,
            CANCEL_CONFIRMATION,
        ] {
            assert!(sentence.contains("explicit confirmation"), "{sentence}");
        }
        let mut exempt = Vec::new();
        let mut confirming = 0;
        for tool in tool_list().into_iter().filter(|t| is_write_tool(&t.name)) {
            let name = tool.name.to_string();
            let text = description(&name);
            assert!(text.ends_with(closing_sentence_of(&name)), "{name}");
            if text.contains("explicit confirmation") {
                confirming += 1;
                continue;
            }
            exempt.push(name);
        }
        // The write tools that confirm first: every write but the six carved out.
        assert_eq!(confirming, 55);
        // Pinned so a new write tool cannot silently join either carve-out.
        let carved_out: Vec<&str> = STATED_CHANGE_TOOLS
            .iter()
            .chain(PLAY_TOOLS.iter())
            .copied()
            .collect();
        let mut exempt_sorted = exempt.clone();
        exempt_sorted.sort();
        let mut carved_sorted = carved_out.clone();
        carved_sorted.sort();
        assert_eq!(exempt_sorted, carved_sorted);

        // What each kind's sentence makes the assistant show (these lists lived in the
        // instructions too; the sentence each write tool ends with is now their one home).
        assert!(CARD_CONFIRMATION.contains(
            "the exact cards (name, set, collector number, quantity, foil or not, \
                 image link)"
        ));
        assert!(CARD_CONFIRMATION.contains("image link"));
        assert!(PRODUCT_CONFIRMATION.contains(
            "name, set, quantity, foil or not, and which list (collection or wish list)"
        ));
        assert!(PRODUCT_CONFIRMATION.contains("which list"));
        assert!(DECK_CONFIRMATION.contains("section, and which deck"));
        assert!(DECK_CARDS_CONFIRMATION.contains("section, and which deck"));
        assert!(SECTION_CONFIRMATION.contains("which deck and section"));
        assert!(SECTION_DELETE_CONFIRMATION.contains("which deck and section"));
        assert!(RESTORE_CONFIRMATION.contains("what the deck will gain and lose"));
        assert!(
            RESTORE_CONFIRMATION.contains("which deck and which snapshot (its label and date)")
        );
        assert!(
            SNAPSHOT_CONFIRMATION.contains("which deck and which snapshot (its label and date")
        );
        assert!(FOLDER_CONFIRMATION.contains("which folder or deck, and its new name or place"));
        assert!(SECTION_CONFIRMATION.contains("its new name, place or flag"));
        assert!(COLLECTION_ADD_CONFIRMATION.contains("which deck or precon"));
        assert!(COLLECTION_ADD_CONFIRMATION.contains("how many cards and copies"));
        assert!(COLLECTION_ADD_CONFIRMATION.contains("calling it again adds them again"));
        for phrase in [
            "which deck will be copied",
            "whose it is when it is another user's public deck",
            "what the copy will be called",
        ] {
            assert!(COPY_CONFIRMATION.contains(phrase), "{phrase}");
        }
        assert!(SHARING_CONFIRMATION.contains("visible to anyone on the internet"));
        assert!(SHARING_CONFIRMATION.contains("(or stops being visible)"));
        assert!(SHARING_CONFIRMATION.contains("at which public URL"));
        for phrase in [
            "show the user the source",
            "the mode and what it does",
            "will be removed from the collection",
        ] {
            assert!(COLLECTION_IMPORT_CONFIRMATION.contains(phrase), "{phrase}");
        }
        for phrase in [
            "show the user the source",
            "its name, card count and the cards left out",
            "the new deck keeps the provider's deck name",
            "creates a second deck",
        ] {
            assert!(DECK_IMPORT_CONFIRMATION.contains(phrase), "{phrase}");
        }
        for phrase in [
            "the card or sealed product (name, set), the finish, the direction and the threshold \
             in USD",
            "for a change or deletion which existing alert",
        ] {
            assert!(ALERT_CONFIRMATION.contains(phrase), "{phrase}");
        }
        assert!(GAME_EDIT_CONFIRMATION.contains("which game"));
        assert!(GAME_EDIT_CONFIRMATION.contains("each setting's new value"));
        assert!(PLAYER_CONFIRMATION.contains("which game and which player"));
        assert!(PLAYER_CONFIRMATION.contains("what changes"));
        // A deletion that cannot be taken back says so where it is confirmed.
        for name in [
            "delete_deck",
            "delete_deck_snapshot",
            "delete_life_game",
            "remove_life_player",
            "delete_league",
            "delete_price_alert",
        ] {
            assert!(description(name).contains("cannot be undone"), "{name}");
        }
        assert!(description("delete_deck").contains("the confirmation must name that deck"));
        assert!(GAME_DELETE_CONFIRMATION.contains("cannot be undone"));
        assert!(PLAYER_REMOVE_CONFIRMATION.contains("cannot be undone"));
        let start = description("start_life_game");
        for phrase in ["seat", "deck or commander", "format", "starting life"] {
            assert!(start.contains(phrase), "start_life_game must show {phrase}");
        }
        let finish = description("finish_life_game");
        for phrase in [
            "the winner, or a draw",
            "result, life totals, players and history can no longer be changed",
            "explicit confirmation",
        ] {
            assert!(
                finish.contains(phrase),
                "finish_life_game must say {phrase}"
            );
        }
    }

    #[test]
    fn every_previewable_tool_says_so_and_previews_first() {
        // The previewable tools are read off the input schemas (a `preview` property).
        let previewable: Vec<String> = tool_list()
            .iter()
            .filter(|tool| {
                tool.input_schema
                    .get("properties")
                    .and_then(|p| p.as_object())
                    .is_some_and(|p| p.contains_key("preview"))
            })
            .map(|tool| tool.name.to_string())
            .collect();
        // Only a write tool takes one, and every one words the parameter alike.
        for name in &previewable {
            assert!(is_write_tool(name), "{name}");
            let tool = tool_list()
                .into_iter()
                .find(|t| t.name == *name)
                .expect("listed");
            let said = tool.input_schema["properties"]["preview"]["description"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            for phrase in ["Dry run", "writes nothing", "marked `preview: true`"] {
                assert!(
                    said.contains(phrase),
                    "{name}'s preview must say {phrase}: {said}"
                );
            }
        }
        let mut sorted = previewable.clone();
        sorted.sort();
        assert_eq!(
            sorted,
            [
                "add_binder_gaps_to_wish_list",
                "add_cards",
                "add_deck_cards",
                "add_deck_to_collection",
                "add_products",
                "change_card_printings",
                "change_deck_card_printings",
                "delete_deck_section",
                "fill_binder_gaps",
                "import_collection",
                "import_deck",
                "move_deck_cards",
                "remove_cards",
                "remove_deck_cards",
                "remove_products",
                "restore_deck_snapshot",
            ]
        );
        // A previewable tool's own description offers it, and its closing sentence makes the
        // preview the first call, with the real call only after explicit confirmation; no
        // other write tool's closing sentence mentions a preview (it would be refused).
        for tool in tool_list().iter().filter(|t| is_write_tool(&t.name)) {
            let name = tool.name.as_ref();
            let closing = closing_sentence_of(name);
            if previewable.iter().any(|p| p == name) {
                assert!(description(name).contains("preview: true"), "{name}");
                assert!(closing.contains("preview: true"), "{name}");
                assert!(closing.contains("explicit confirmation"), "{name}");
            } else {
                assert!(!closing.contains("preview"), "{name}");
            }
        }
        assert!(CARD_CONFIRMATION.starts_with("First call this with preview: true"));
        // A link import cannot be previewed, and both imports say so.
        for name in ["import_collection", "import_deck"] {
            assert!(
                description(name).contains("a link cannot be previewed"),
                "{name}"
            );
        }
    }

    #[test]
    fn the_write_descriptions_state_what_a_change_does_not_undo() {
        assert!(description("delete_deck").contains("cannot be undone"));
        // Deleting a section re-files its cards, and the last section stays; the update says
        // what the flag means.
        let delete = description("delete_deck_section");
        assert!(delete.contains("re-filed into the deck's first remaining section"));
        assert!(delete.contains("merged with copies"));
        assert!(delete.contains("last section of a deck cannot be deleted"));
        assert!(description("update_deck_section").contains("don't count as part of the deck"));
        // Deleting a folder keeps its decks.
        let delete = description("delete_deck_folder");
        assert!(delete.contains("decks are kept"), "{delete}");
        assert!(delete.contains("unfiled"), "{delete}");
        // A restore replaces contents only and is undoable through its own snapshot; a deleted
        // snapshot is gone.
        let restore = description("restore_deck_snapshot");
        for phrase in [
            "how to undo deck edits",
            "name, format, description, folder and sharing are never changed",
            "`undo_snapshot`: restoring that `snapshot_id` undoes this restore",
            "skipped",
        ] {
            assert!(restore.contains(phrase), "{phrase}: {restore}");
        }
        assert!(description("delete_deck_snapshot").contains("cannot be undone"));
        // Snapshot first, confirmed with the edit — one confirmation for the plan, never none.
        let snapshot = description("snapshot_deck");
        assert!(snapshot.contains("Take one before a multi-step deck edit"));
        assert!(SNAPSHOT_CONFIRMATION.contains(
            "a snapshot shown as the first step of a deck edit is confirmed together with that \
             edit"
        ));
        assert!(INSTRUCTIONS.contains("snapshot_deck before a multi-step deck edit"));
        assert!(INSTRUCTIONS.contains("restore_deck_snapshot to undo"));
        // The automatic snapshot before an edit: at most one per half hour, the earliest one
        // undoes a long session — and a preview takes none (said where the preview is asked
        // for, on the five previewable deck edits).
        for phrase in [
            "this first saves an automatic snapshot, `auto_snapshot`",
            "Unless an edit saved one in the last half hour",
            "restoring it (restore_deck_snapshot) undoes every edit since",
            "in a long session, the whole session",
        ] {
            assert!(AUTO_SNAPSHOT_RULE.contains(phrase), "{phrase}");
        }
        for sentence in [DECK_CARDS_CONFIRMATION, SECTION_DELETE_CONFIRMATION] {
            assert!(
                sentence.contains("(nothing is written, and no automatic snapshot is taken)"),
                "{sentence}"
            );
        }
        // Exactly the tools that change an existing deck's cards or sections say they take
        // that snapshot — before their closing confirmation sentence, which stays last.
        for tool in tool_list() {
            let name = tool.name.as_ref();
            let takes_one = matches!(
                name,
                "add_deck_cards"
                    | "remove_deck_cards"
                    | "move_deck_cards"
                    | "change_deck_card_printings"
                    | "create_deck_section"
                    | "update_deck_section"
                    | "delete_deck_section"
                    | "reorder_deck_sections"
            );
            assert_eq!(
                description(name).contains(AUTO_SNAPSHOT_RULE),
                takes_one,
                "{name}"
            );
        }
        // Compare against a snapshot, list them, delete one.
        assert!(description("compare_decks").contains("what changed since that snapshot"));
        // A sealed product is never its cards.
        for name in ["add_products", "remove_products"] {
            assert!(description(name).contains("never the cards"), "{name}");
            assert!(
                description(name).contains("adding a product does not add its cards"),
                "{name}"
            );
        }
    }

    #[test]
    fn add_deck_to_collection_is_an_additive_write_that_warns_it_repeats() {
        assert!(is_write_tool("add_deck_to_collection"));
        let annotations = tool("add_deck_to_collection")
            .annotations
            .expect("annotated");
        assert_eq!(annotations.destructive_hint, Some(false));
        assert_eq!(annotations.idempotent_hint, Some(false));
        let description = description("add_deck_to_collection");
        for phrase in [
            "maybeboards don't count",
            "NOT idempotent",
            "twice adds everything twice",
            "does not touch the wish list or the deck",
            "10 calls a minute",
        ] {
            assert!(description.contains(phrase), "{phrase}: {description}");
        }
    }

    #[test]
    fn the_binder_gap_writes_are_additive_previewable_and_say_what_they_leave_alone() {
        for name in ["fill_binder_gaps", "add_binder_gaps_to_wish_list"] {
            assert!(is_write_tool(name), "{name}");
            let annotations = tool(name).annotations.expect("annotated");
            assert_eq!(annotations.destructive_hint, Some(false), "{name}");
            assert!(description(name).contains("10 calls a minute"), "{name}");
        }
        for name in ["list_binders", "get_binder", "find_binders_with_card"] {
            assert!(!is_write_tool(name), "{name}");
        }
        let fill = description("fill_binder_gaps");
        assert!(fill.contains("Adds nothing to the collection"), "{fill}");
        assert!(
            fill.contains("a standalone binder can't be filled"),
            "{fill}"
        );
        assert!(BINDER_FILL_CONFIRMATION.contains("which cards go into which pockets"));
        let wish = description("add_binder_gaps_to_wish_list");
        assert!(wish.contains("a second call adds nothing"), "{wish}");
        assert!(wish.contains("The binder is unchanged"), "{wish}");
        assert!(BINDER_WISHLIST_CONFIRMATION.contains("which binder and the preview's counts"));
        // Any printing, never only the exact one named: an assistant's card id is usually the
        // newest printing of a name.
        assert!(description("find_binders_with_card").contains("any printing of it"));
        assert!(description("get_binder").contains("what's left to finish it"));
        assert!(description("get_buy_list").contains("\"binder\" the gaps to buy"));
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
            let text = tool.description.as_deref().unwrap_or_default();
            assert!(text.contains(STATED_CHANGE), "{}", tool.name);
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
        // The instructions carry the same carve-out, scoped to exactly these two tools (the
        // scope itself is pinned by `every_tool_the_instructions_name_is_real_…`).
        assert!(INSTRUCTIONS.contains(
            "The only exceptions: change_life and undo_life_change, which you call only for a \
             change the user has explicitly stated, never one you inferred or guessed"
        ));
        assert!(INSTRUCTIONS.contains("list_life_games with status \"active\""));
        assert!(description("list_life_games").contains("pass status \"active\""));
        // A seat's deck comes from the deck-listing tool — there is no second way to name one.
        for name in ["start_life_game", "add_life_player", "update_life_player"] {
            assert!(
                description(name).contains("deck_id from list_decks"),
                "{name}"
            );
        }
        // The player tools never change life.
        assert!(description("update_life_player").contains("This never changes life"));
        assert!(description("reorder_life_players").contains("Life and history are unchanged"));
    }

    #[test]
    fn the_play_carve_out_is_the_users_request_and_covers_only_the_assistants_seat() {
        let carve_out = [
            play::join::join_tool(),
            play::deck::tool(),
            play::action::tool(),
            play::join::leave_tool(),
        ];
        assert_eq!(
            carve_out
                .iter()
                .map(|t| t.name.as_ref())
                .collect::<Vec<_>>(),
            PLAY_TOOLS
        );
        for phrase in [
            "only when the user has explicitly asked you to play in that room (naming its code)",
            "need no per-move confirmation",
            "This covers only your seat in that room",
            "never another seat, another room, or any other tool",
        ] {
            assert!(PLAY_CARVE_OUT.contains(phrase), "{phrase}");
        }
        assert!(!PLAY_CARVE_OUT.contains("explicit confirmation"));
        for tool in &carve_out {
            let text = tool.description.as_deref().unwrap_or_default();
            assert!(text.ends_with(PLAY_CARVE_OUT), "{}", tool.name);
            assert!(!text.contains("explicit confirmation"), "{}", tool.name);
            assert!(is_write_tool(&tool.name), "{}", tool.name);
        }
        // The one play read is not a write, and none of them takes a preview.
        assert!(!is_write_tool(play::table::NAME));
        // The instructions carry the same rule, scoped to these four tools, and point at the
        // how-to — which lives in the play tools' own descriptions (below).
        for phrase in [
            "join_play_room, load_play_deck, play_action and leave_play_room — join a room, load \
             a deck or leave only when the user has explicitly asked you to play in that room \
             (naming its code)",
            "need no per-move confirmation. That covers only your seat in that room — never \
             another seat, another room, or any other tool",
            "get_play_table's description says how to play a game",
        ] {
            assert!(INSTRUCTIONS.contains(phrase), "{phrase}");
        }
        // Joining takes the assistant's own seat, and asks it to leave a public precon alone.
        let join = description(play::join::JOIN_NAME);
        for phrase in [
            "Take your own seat — an assistant seat, separate from the user's",
            "A precon the user plays is public data the deck seal can't withhold: don't look it \
             up during the game unless the user asks you to",
        ] {
            assert!(join.contains(phrase), "{phrase}");
        }
        // The one play read states the deck seal as enforced, and the precon gap — and the
        // how-to: read → act → wait, honest play, no claims about hidden zones.
        let table = tool(play::table::NAME);
        let table = table.description.as_deref().unwrap_or_default();
        for phrase in [
            "the decks loaded at the other seats are sealed too: the deck tools refuse them as in \
             play against you, and so does a deck resource read",
            "From the moment you are seated until the table's game ends (or it is closed, or \
             your own seat is out — conceded or eliminated)",
            "list_decks and get_public_profile show only their header, find_decks_with_card \
             leaves them out, and get_needed_cards, get_buy_list from the decks and \
             get_shared_cards over every deck or a folder wait for the game to end",
            "The user's other decks and your own stay readable",
            "a precon an opponent plays is public, so don't look it up unless the user asks",
            "The table enforces who may touch what, not the rules of Magic: play by the rules \
             honestly, and never claim to see what your seat cannot",
            "shown_to: read them, but they are not public — don't repeat them in chat",
            "when the game starts, read the full table once and decide any mulligan before \
             waiting for your turn",
            "Keep calls few",
            "read the full table when you need the board (at the start of your turn)",
            // The cheap wait, and how the user gets the assistant's attention mid-turn.
            "pass wait_seconds 45 with wait_until \"your_turn\", detail \"summary\" \
             and after_log_id (the newest log id you have seen)",
            "Pass after_log_id (or since_version), or a your_turn wait on a table you haven't \
             read answers at once",
            "Stop waiting once the game has finished or your seat is out",
            "use wait_until \"change\" if the user wants you to keep watching",
            "or another player chats (the user gets your attention mid-turn that way",
            "tell the user a chat message at the table gets your attention during their turn",
            "keep doing this in the same reply for the whole game instead of ending your reply \
             to wait",
        ] {
            assert!(table.contains(phrase), "{phrase}");
        }
        let action = tool(play::action::NAME);
        let action = action.description.as_deref().unwrap_or_default();
        assert!(action.contains("With detail \"summary\""), "{action}");
        assert!(action.contains("`changed_cards`"), "{action}");
        assert!(action.contains("Pass after_log_id"), "{action}");
        // The batch, its stop rule, and the two recipes; a chat is for what the log can't say.
        for phrase in [
            "`actions` makes several moves (up to 20) in one call, in order, stopping at the \
             first one the table refuses",
            "look_top / search_library only as the last",
            "to start your turn, untap_all, draw 1 and set_phase main1",
            "to cast a spell, tap the lands that pay for it and move_card it, in one call",
            "a chat — in the same call — is for what the log can't say",
        ] {
            assert!(action.contains(phrase), "{phrase}");
        }
        assert!(
            action.contains("play by the rules honestly yourself"),
            "{action}"
        );
        assert!(action.contains("several per call") || action.contains("several moves"));
        assert!(!action.contains("narrate"), "{action}");
        for text in [INSTRUCTIONS, table] {
            assert!(!text.contains("one move at a time"));
            assert!(!text.contains("narrate your moves"));
        }
        // The read teaches the settle and the lighter re-read.
        for phrase in [
            "with since_version (the version you last saw) and settle_seconds 3–5 so a burst \
             of small changes",
            "card_text false leaves it all out",
            "use it once you know the cards",
        ] {
            assert!(table.contains(phrase), "{phrase}");
        }
        // Leaving states the tombstone exactly.
        let leave = tool(play::join::LEAVE_NAME);
        assert!(
            leave
                .description
                .as_deref()
                .unwrap_or_default()
                .contains("Leaving doesn't lift the deck seal")
        );
        // Host-only verbs stay with the human host: the action schema never offers them.
        let schema = serde_json::to_string(&*tool("play_action").input_schema).unwrap();
        for withheld in ["set_active", "end_game"] {
            assert!(!schema.contains(withheld), "{withheld}");
        }
    }

    /// Every property name in a JSON schema, at any depth (`properties`, `items`, `$defs`,
    /// `anyOf` … — whatever nests).
    fn property_names(schema: &serde_json::Value, out: &mut Vec<String>) {
        match schema {
            serde_json::Value::Object(map) => {
                if let Some(serde_json::Value::Object(properties)) = map.get("properties") {
                    out.extend(properties.keys().cloned());
                }
                map.values().for_each(|inner| property_names(inner, out));
            }
            serde_json::Value::Array(items) => {
                items.iter().for_each(|inner| property_names(inner, out));
            }
            _ => {}
        }
    }

    /// The deck seal's structural pin (`mcp::seal`): the dispatch refuses a call naming a
    /// sealed deck by reading the argument keys in `DECK_ARGUMENTS`, so a tool must never
    /// address a deck under any other name. Every input property that mentions a deck is one
    /// of those keys or a known non-address (a precon's `deck_type` string); a snapshot is
    /// only ever addressed beside the deck it belongs to. A new tool taking, say, `source_deck`
    /// fails here until the seal reads that key.
    #[test]
    fn every_deck_a_tool_can_address_is_one_the_seal_reads() {
        use crate::mcp::seal::DECK_ARGUMENTS;
        /// Deck-ish property names that address no deck of an account.
        const NOT_A_DECK: &[&str] = &["deck_type"];
        let mut addressing = 0;
        for tool in tool_list() {
            let schema = serde_json::Value::Object((*tool.input_schema).clone());
            let mut names = Vec::new();
            property_names(&schema, &mut names);
            for name in &names {
                if name.contains("deck") {
                    assert!(
                        DECK_ARGUMENTS.contains(&name.as_str())
                            || NOT_A_DECK.contains(&name.as_str()),
                        "{}: input property `{name}` names a deck under a key the seal does not \
                         read — add it to mcp::seal::DECK_ARGUMENTS",
                        tool.name
                    );
                }
                if name.contains("snapshot") {
                    assert!(
                        names.iter().any(|n| n == "deck_id" || n == "other_deck_id"),
                        "{}: `{name}` addresses a snapshot without its deck",
                        tool.name
                    );
                }
            }
            if names.iter().any(|n| DECK_ARGUMENTS.contains(&n.as_str())) {
                addressing += 1;
            }
        }
        // A sanity floor: the walk really sees the deck tools' arguments.
        assert!(addressing >= 25, "{addressing}");
    }

    #[test]
    fn the_instructions_point_at_the_deck_resources_and_the_prompts() {
        assert!(INSTRUCTIONS.contains(&format!(
            "The user's decks are also attachable resources ({})",
            crate::mcp::resources::DECK_URI_TEMPLATE
        )));
        assert!(INSTRUCTIONS.contains("prompts are canned workflows over these same tools"));
        // What a deck resource carries is said where it is listed.
        let templates = crate::mcp::resources::templates();
        let template = serde_json::to_string(&templates).expect("serializes");
        assert!(template.contains("as get_deck reads it"), "{template}");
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

    /// `arguments` as the JSON object a `tools/call` carries.
    fn object(arguments: serde_json::Value) -> JsonObject {
        arguments.as_object().cloned().expect("an object")
    }

    #[test]
    fn a_write_tool_refuses_an_argument_its_schema_does_not_declare() {
        // Every write tool has a schema of named properties to check against, and every one of
        // its own properties passes.
        let writes: Vec<Tool> = tool_list()
            .into_iter()
            .filter(|tool| is_write_tool(&tool.name))
            .collect();
        assert_eq!(writes.len(), WRITE_TOOL_ARGUMENTS.len());
        for tool in &writes {
            let declared = &WRITE_TOOL_ARGUMENTS[tool.name.as_ref()];
            assert!(!declared.is_empty(), "{}", tool.name);
            let all: JsonObject = declared
                .iter()
                .map(|key| (key.clone(), serde_json::Value::Bool(true)))
                .collect();
            assert_eq!(refuse_undeclared_arguments(&tool.name, Some(&all)), None);
            assert_eq!(refuse_undeclared_arguments(&tool.name, None), None);
        }

        // `play_action`'s move is a tagged union under one `action` key: the top-level keys are
        // the wrapper's, the move's own fields are serde's, and a real move passes the guard.
        assert_eq!(
            WRITE_TOOL_ARGUMENTS["play_action"]
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            [
                "action",
                "actions",
                "after_log_id",
                "detail",
                "game",
                "room_code"
            ]
        );
        // The batch form is declared too: a batch passes the guard as a single move does.
        assert_eq!(
            refuse_undeclared_arguments(
                "play_action",
                Some(&object(json!({
                    "room_code": "ABC123",
                    "actions": [{ "type": "untap_all" }, { "type": "draw", "n": 1 }],
                    "detail": "summary"
                })))
            ),
            None
        );
        // Its answer-size switch is declared, so it is never refused as undeclared.
        assert_eq!(
            refuse_undeclared_arguments(
                "play_action",
                Some(&object(json!({
                    "room_code": "ABC123",
                    "action": { "type": "draw", "n": 1 },
                    "detail": "summary",
                    "after_log_id": 41
                })))
            ),
            None
        );
        assert_eq!(
            refuse_undeclared_arguments(
                "play_action",
                Some(&object(json!({
                    "room_code": "ABC123",
                    "action": { "type": "move_card", "card": 1, "to": "battlefield" }
                })))
            ),
            None
        );
        assert!(
            refuse_undeclared_arguments(
                "play_action",
                Some(&object(
                    json!({ "room_code": "ABC123", "action": { "type": "concede" }, "preview": true })
                ))
            )
            .is_some_and(|message| message.contains("play_action has no preview"))
        );

        // `preview` on a tool without one: refused, saying so, nothing changed.
        let message = refuse_undeclared_arguments(
            "delete_deck",
            Some(&object(json!({ "deck_id": 1, "preview": true }))),
        )
        .expect("refused");
        assert!(message.contains("delete_deck has no preview"), "{message}");
        assert!(message.contains("nothing was changed"), "{message}");
        assert!(message.contains("without `preview`"), "{message}");
        // So is `preview: false` there — the key is undeclared whatever its value.
        assert!(
            refuse_undeclared_arguments(
                "delete_deck",
                Some(&object(json!({ "deck_id": 1, "preview": false })))
            )
            .is_some()
        );

        // A misspelled flag on a tool that has a preview: named, nothing changed.
        let message = refuse_undeclared_arguments(
            "add_cards",
            Some(&object(json!({ "items": [], "previw": true }))),
        )
        .expect("refused");
        assert!(message.contains("`previw`"), "{message}");
        assert!(message.contains("nothing was changed"), "{message}");
        assert!(message.contains("preview"), "{message}");

        // `preview` must be a boolean when given: `null` is not "no preview".
        for value in [json!(null), json!("true"), json!(1)] {
            let message = refuse_undeclared_arguments(
                "add_cards",
                Some(&object(json!({ "items": [], "preview": value }))),
            )
            .expect("refused");
            assert!(message.contains("must be true or false"), "{message}");
            assert!(message.contains("nothing was changed"), "{message}");
        }
        for value in [json!(true), json!(false)] {
            assert_eq!(
                refuse_undeclared_arguments(
                    "add_cards",
                    Some(&object(json!({ "items": [], "preview": value })))
                ),
                None
            );
        }

        // A read tool is left alone: an ignored argument on a read changes nothing.
        assert_eq!(
            refuse_undeclared_arguments(
                "search_cards",
                Some(&object(
                    json!({ "queries": ["x"], "preview": true, "bogus": 1 })
                ))
            ),
            None
        );

        // The instructions tell the assistant so, right after the preview rule.
        assert!(INSTRUCTIONS.contains(
            "No other tool takes `preview`, and a tool that changes anything refuses an \
             argument it does not list."
        ));
    }

    /// The byte budget for the serialized tool list (`tools/list`'s `tools`): every tool's
    /// name, title, description, annotations and input schema, all sent to the model on every
    /// connection. A new tool or a longer description that trips it should trim first (see
    /// `print_tool_sizes` for where the bytes are) and raise this number deliberately; a
    /// wording pass that saves bytes lowers it. Set at the tool-definition diet: the list was
    /// 250,300 bytes before it and 157,908 after; 160,279 once `play_action`'s moves were
    /// closed (`additionalProperties: false` on each) and the bracket ladder, the off-Monday
    /// sale days and the table's counter and token caps were described — rounded up then to
    /// the next whole KiB (157 KiB). Raised deliberately to 169 KiB for the twelve league tools
    /// (172,267 bytes with them, after trimming their confirmation sentences and `get_league`).
    /// Raised deliberately to 170 KiB for the two printer tools (173,734 bytes with them; their
    /// descriptions already trimmed to the confirmation rule and the rate sentence — the full
    /// list is measured, though a deployment without printers serves 1,320 bytes less).
    /// Raised deliberately to 175 KiB for the five binder tools and `get_buy_list`'s `binder`
    /// source (179,028 bytes with them, about 5,300 of it theirs, after trimming their
    /// descriptions to the confirmation rule, the rate sentence and what each field means).
    /// Raised deliberately to 179 KiB for the four further printer tools — `print_slip`,
    /// `print_test_page`, `list_print_jobs`, `cancel_print_job` (182,442 bytes with them, about
    /// 3,400 of it theirs, half of that `print_slip`'s schema: the helper ids and the custom
    /// token's bounds, which save a catalog tool).
    const TOOL_LIST_BUDGET_BYTES: usize = 179 * 1024;

    #[test]
    fn the_tool_list_stays_under_its_byte_budget() {
        let size = serde_json::to_string(&tool_list())
            .expect("serializes")
            .len();
        assert!(
            size <= TOOL_LIST_BUDGET_BYTES,
            "the tool list is {size} bytes, over its {TOOL_LIST_BUDGET_BYTES}-byte budget: trim \
             first (cargo test --bin tcglense-api print_tool_sizes -- --ignored --nocapture), \
             then raise the budget deliberately"
        );
    }

    /// The measuring tool for the tool list's size: each tool's serialized bytes, description
    /// bytes and input-schema bytes, largest first, then the totals and the instructions'
    /// length. `cargo test --bin tcglense-api print_tool_sizes -- --ignored --nocapture`.
    #[test]
    #[ignore = "a report, not a check: run it with --ignored --nocapture"]
    fn print_tool_sizes() {
        let mut rows: Vec<(String, usize, usize, usize)> = tool_list()
            .iter()
            .map(|tool| {
                let total = serde_json::to_string(tool).expect("serializes").len();
                let description = tool.description.as_deref().map_or(0, str::len);
                let schema = serde_json::to_string(&*tool.input_schema)
                    .expect("serializes")
                    .len();
                (tool.name.to_string(), total, description, schema)
            })
            .collect();
        rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        println!(
            "{:<28} {:>8} {:>12} {:>8}",
            "tool", "bytes", "description", "schema"
        );
        for (name, total, description, schema) in &rows {
            println!("{name:<28} {total:>8} {description:>12} {schema:>8}");
        }
        let sum = |pick: fn(&(String, usize, usize, usize)) -> usize| -> usize {
            rows.iter().map(pick).sum()
        };
        println!(
            "{:<28} {:>8} {:>12} {:>8}",
            format!("all {} tools (sum)", rows.len()),
            sum(|r| r.1),
            sum(|r| r.2),
            sum(|r| r.3)
        );
        println!(
            "serialized tool list: {} bytes (budget {TOOL_LIST_BUDGET_BYTES})",
            serde_json::to_string(&tool_list())
                .expect("serializes")
                .len()
        );
        println!(
            "instructions: {} characters, {} bytes (cap {INSTRUCTIONS_MAX_CHARS} characters)",
            INSTRUCTIONS.chars().count(),
            INSTRUCTIONS.len()
        );
    }
}
