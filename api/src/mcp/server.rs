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
    alerts, art_tags, buildable_precons, buy_list, card_detail, card_printings, catalog_info,
    deck_analysis, deck_cards, deck_compare, deck_containing, deck_copy, deck_folders, deck_move,
    deck_needed, deck_printings, deck_section_write, deck_shared, deck_snapshots,
    deck_to_collection, deck_write, decks, holdings, holdings_analysis, holdings_list, keywords,
    life, oracle_tags, play, precons, printings, product_adjust, product_analysis,
    product_holdings, products, public_profile, releases, rules, search, sets, sharing,
    transfer::{collection_import, deck_export, deck_import, holdings_export},
};
use super::{prompts, resources};

/// Shown to the assistant at connect (`initialize` / `server/discover`). It orients and
/// states the rules; each tool's own description carries its detail. The closing sentence
/// names every write tool (a unit test holds it to `is_write_tool`).
pub const INSTRUCTIONS: &str = "TCGLense is a trading-card collection tracker. To add cards, \
call search_cards once with all the names the user gave and pick the best match per name: the \
first result is the newest printing unless you named a set, so when the user wants a particular \
printing put its set code (and collector number) in the query or use list_printings. When the \
user describes a card by its artwork or other traits, call search_art_tags for the things \
depicted, then search_cards with a filter such as art:<slug> set:<code> t:<type> (several art: \
terms narrow). For cards that fill a role (ramp, removal, card draw — e.g. \"ramp in Golgari under \
$2 that I own\"), call search_oracle_tags for the role, then filter search_cards (or list_holdings \
for the user's own cards) with otag:<slug> plus other terms, e.g. otag:ramp id<=bg usd<2. To explain a rules keyword (such as ward), call search_keywords with its name; \
for cards that have one, filter search_cards with kw:<name>. Answer rules questions (layers, \
priority, the stack, state-based actions, combat) from search_rules, by rule number or words: its \
text is the Comprehensive Rules as of the effective_date it returns, so cite the rule numbers and \
that date; a card's own rulings come from get_card. For what is releasing soon or \
recently (sets, precon decks, Secret Lair drops), call list_releases with a date window: its \
dates are the catalog's own, and a drop's sale time is only the usual one, or not known when it says sale_time_unknown. Before every \
add_cards, remove_cards or change_card_printings call, preview it and show the user the exact \
cards it changes — name, set, collector number, quantity, foil or not, and the image link — with \
the resulting counts, and get their explicit confirmation. Quantities are deltas, never absolute counts; foil goes in `foil: \
true`; after a change, report the resulting counts the tool returned; get_holdings reads the \
counts held now. change_card_printings moves held copies to another printing of the same card in \
one call, instead of a remove_cards plus an add_cards. \
search_products and get_product read sealed products (only a product's `contains` cards are \
guaranteed contents); get_product_holdings, list_product_holdings, add_products and \
remove_products read and change the sealed copies the user holds, never the cards inside: adding \
a product does not add its cards. search_precons and get_precon read published preconstructed \
decklists; get_buildable_precons ranks them by how much of each the user's collection already \
holds (what they can build; rate limited like get_buy_list), and get_needed_cards / get_buy_list \
take a precon's slug as `precon` for what it is missing. To work on decks use list_decks and get_deck: a deck is addressed by its deck_id, its \
sections by name (the deck's commander sits in the section named Commander), and a folder by its \
folder_id from list_deck_folders; a deck is filed in at most one folder, and deleting a folder \
keeps its decks. create_deck with from_precon starts a deck from a precon, and with \
from_opening saves one simulated sealed opening (get_product_analysis kind open: its product_id, \
seed and copies) as a deck whose cards sit in a maybeboard section named Pool — one simulated \
opening, not a real copy, and cards the user does not own. The section tools \
create, rename, flag, move and delete a deck's sections by name; deleting one re-files its cards \
into the deck's first remaining section. change_deck_card_printings swaps cards for another \
printing of the same card. Before a multi-step deck edit, take a snapshot with snapshot_deck — \
show it as the plan's first step, so the user's one confirmation covers both. Besides, a card or \
section edit of a deck first saves an automatic snapshot, returned as auto_snapshot, unless an \
edit saved one in the last half hour (restoring it undoes every edit since — in a long session \
the earliest one undoes the whole session; a preview takes none). \
restore_deck_snapshot undoes deck edits (\"undo that\"): it puts back a snapshot's sections and \
cards, never the deck's name, format or description, after taking its own automatic snapshot \
(undo_snapshot) — restoring that one undoes the restore. list_deck_snapshots lists a deck's \
snapshots, compare_decks with a snapshot_id says what changed since one, and \
delete_deck_snapshot deletes one. The user's decks are also attachable resources \
(tcglense://deck/{deck_id}) carrying the same data as get_deck, and this server's prompts are \
canned workflows over these same tools. get_deck_analysis runs one `kind` per call (stats, odds, \
legality, mana, roles, bracket, tokens, combos, pricing, suggestions, goldfish) on one of the \
user's decks \
(deck_id), a precon (precon, a slug from search_precons, with no copy needed) or someone's \
public deck (deck_id and handle) — suggestions only for the user's own decks, pricing not for a \
precon: the bracket is a floor, not a verdict, odds with a role group are a floor too, and \
combos with `available: false` are unknown, not none. add_deck_to_collection adds every card of a deck or precon to the collection: \
additive, not idempotent. get_deck_analysis, add_deck_to_collection and create_deck's \
from_opening are rate limited (a \
budget shared with the TCGLense app). TCGLense also tracks games with its life counter: to find \
the game being played, call list_life_games with status \"active\" — player ids come from that \
game (get_life_game reads one in full, get_deck_records a deck's results); a player's deck is \
its deck_id from list_decks. get_card reads one printing in full (rules text, legality, prices) \
and, with `include`, its rulings, price history, combos, sealed products, precons, art tags and \
oracle tags. \
list_sets and get_set browse sets; a set's cards come from search_cards with the filter \
set:<code> unique:prints (without unique:prints a card's variants in the set collapse into one \
row) and its collector numbers from set:<code> unique:prints (cn:1 or cn:2 …). search_cards, \
list_printings and list_holdings take compact: true for long listings — one links object of URL \
templates instead of per-card links; build a card's image link from links.card_image. \
get_catalog_info lists the deck formats, sealed product types and precon types (the exact \
strings a deck's format and the search tools' `type` take) and how fresh the card, price and \
sealed data is. Prices are in USD (`usd`, `usd_foil`, `usd_etched` and `*_usd` fields) — except \
get_card's `eur` (already euros) and `tix` (Magic Online tickets), which are never converted: \
get_account gives the user's username and handle, and their display currency with the rate from \
USD, so you can quote prices the way the TCGLense app shows them. \
get_product_analysis reads a sealed product's price history, its expected value (an average over \
many openings, not what a copy holds), one simulated opening, or the products that contain it. \
list_holdings pages through the cards on the collection or wish list (held-copy filters such as \
finish are arguments, never query terms) and get_holdings_analysis reads one summary or \
analytics `kind` per call (summary, sets, set_drops and set_subtypes for one set's held cards by \
Secret Lair drop or treatment, product_sets for held sealed products by set, breakdown, \
set_missing for the printings of one set the collection lacks and what they would cost; \
value_history, value_change, movers and set_missing for the collection only — a mover's change \
is one copy's price); with a handle both read another user's public list, and get_holdings counts cards on one \
public list per call. import_collection imports a pasted card list or CSV export, or an Archidekt \
collection link, into the collection: mode merge (default) adds on top, overwrite sets the \
imported cards' counts, replace deletes every owned card the import does not hold; a link import \
runs in the background, so poll get_import_job with its job_id. import_deck creates a new deck \
from a deck link or pasted list. export_holdings (the collection or wish list) and export_deck \
return importable text a page at a time — keep asking for next_page while truncated. \
import_collection, import_deck and export_holdings are rate limited too. copy_deck duplicates \
one of the user's decks, or with a handle another user's public deck, into a new private deck of \
theirs; add_deck_to_collection takes a handle the same way. compare_decks says what differs \
between two of the user's decks (folded by card name: a printing swap is no difference). \
get_needed_cards lists the cards the user's decks need beyond their collection, and get_buy_list \
turns that or the wish list into a buy list with a TCGplayer Mass Entry link to give the user \
(it shares the app's analytics rate limit); both take demand \"max\" when the user moves cards \
between decks rather than buying a copy for each. find_decks_with_card says which of the \
user's decks hold a card (any printing), and get_shared_cards lists the cards the user owns \
that several of their decks (all, chosen deck_ids or a folder) run in more copies than they \
hold — what must move between decks (rate limited like get_buy_list). get_sharing reads what \
the user shares publicly (their collection, wish list and decks; sharing needs a username) and \
set_sharing makes one of them public or \
private. get_public_profile reads another player's public profile by their handle (e.g. \
alice-0001), and list_decks, get_deck and list_product_holdings take that `handle` to read their \
public decks and sealed products — only what they made public. update_life_game edits a game's \
name, format or tracked counters and delete_life_game deletes it; add_life_player, \
update_life_player, remove_life_player and reorder_life_players change an active game's players, \
never their life. list_price_alerts reads the user's price alerts (a card or sealed product, a \
USD threshold below or above which it notifies) and whether any notification channel is set up; \
create_price_alert, update_price_alert and delete_price_alert change the alerts. Notification \
channels (Discord, Telegram, email) cannot be read or changed here: when none is set up, tell \
the user to set one up in the TCGLense app, or no alert reaches them. The user can also play a \
game of Magic against you at TCGLense's online play table: they open a table in the app \
and give you its code; join_play_room takes your own assistant seat (never theirs), \
load_play_deck loads your deck (a deck_id from list_decks or a precon slug), and the host starts \
the game. When the game starts, read the full table once and decide any mulligan \
before waiting for your turn. Keep calls few: read the full table once at the start of your turn \
(card_text false once you know the cards), make your moves with play_action and detail \
\"summary\", several per call with `actions` (untap_all, draw and set_phase main1 to start a \
turn; the land taps and move_card to cast), and pass after_log_id on your moves too; then call \
get_play_table with wait_until \"your_turn\", detail \"summary\", wait_seconds 45 and \
after_log_id (the newest log id you have seen), again and again until it is your turn or the \
user chats — and keep doing this in the same reply for the whole game instead of ending your \
reply to wait. On your turn, await the user's response with wait_until \"change\", \
since_version (the version you last saw) and settle_seconds 3–5. Stop waiting once the game has finished or your seat is out: the wait then \
answers at once (use wait_until \"change\" if the user wants you to keep watching). Tell the \
user a chat message at the table gets your attention during their turn. The table enforces who may touch what, not the rules of Magic: play by the rules \
honestly, never claim to see what your seat cannot — another player's hand or sideboard, a \
library card nobody revealed, a face-down card you don't control or may not look at in exile — and as the log says each move, \
chat (in the same call) only what it can't. The table hides the user's hand (all but the cards \
they reveal to the table or show to your seat: marked revealed or shown_to — a card shown to \
your seat alone is not public, so don't repeat it in chat) and sideboard (you see only its \
count) and every library from you — except the top cards a seat reveals to the \
whole table (its library_top, your own seat's included), which are public and yours to use — \
and from the moment you are seated until that table's \
game ends (or it is closed), this connection can't read a deck loaded at another seat there — \
the user's or another player's: a tool call or resource read naming it is refused as in play \
against you, list_decks and get_public_profile show only its header, find_decks_with_card \
leaves it out, and get_needed_cards, get_buy_list from the decks and get_shared_cards over \
every deck or a folder wait for the game to end. Leaving the table before its game starts \
doesn't lift it while the table is still a lobby; once you are out of the game (conceded or \
eliminated) it lifts. The user's other decks stay readable, and so does the deck you play. A \
precon the user plays is public data the seal can't withhold: don't look it up during the game \
unless the user asks you to. leave_play_room gives up your seat before the game starts; once it \
has, concede with play_action. Preview first: \
add_cards, remove_cards, change_card_printings, add_products, remove_products, \
add_deck_to_collection, import_collection, import_deck, add_deck_cards, remove_deck_cards, \
move_deck_cards, change_deck_card_printings, delete_deck_section and restore_deck_snapshot take \
`preview: true` — call with it, show the user the result, and make the real call only after \
their explicit confirmation. A preview writes nothing and returns what the real call would, \
marked `preview: true`; it still needs a write-capable connection and counts against the same \
rate limits. No other tool takes `preview`: a tool that changes anything refuses an argument \
it does not list, and changes nothing. import_collection and import_deck preview pasted content \
only: a link import cannot be previewed, so for one show the source and mode as below. Before every call that \
changes anything (add_cards, remove_cards, change_card_printings, add_products, \
remove_products, import_collection, import_deck, create_deck, update_deck, delete_deck, \
copy_deck, add_deck_cards, \
remove_deck_cards, move_deck_cards, change_deck_card_printings, create_deck_section, \
update_deck_section, delete_deck_section, reorder_deck_sections, snapshot_deck, \
restore_deck_snapshot, delete_deck_snapshot, create_deck_folder, \
rename_deck_folder, delete_deck_folder, move_deck_to_folder, add_deck_to_collection, \
set_sharing, start_life_game, finish_life_game, update_life_game, delete_life_game, \
add_life_player, update_life_player, remove_life_player, reorder_life_players, \
create_price_alert, update_price_alert, delete_price_alert) show the user exactly what will \
change — for deck cards: name, set, collector number, quantity, foil or not, section, and which \
deck; for sealed products: name, set, quantity, foil or not, and which list; for \
import_collection: the source, the mode, and for replace that every card not in the import is \
removed from the collection; for import_deck: the source and the new deck's name; for a section \
or folder: which one, and its new name or place; for a snapshot: which deck and which snapshot \
(its label and date), and for restore_deck_snapshot what the deck gains and loses \
(compare_decks); for add_deck_to_collection: which deck or \
precon, how many cards, and that calling it again adds them again; for copy_deck: which deck is \
copied (and whose, for another user's public deck) and what the copy will be called; for \
set_sharing: which list or deck becomes visible to anyone on the internet (or stops being \
visible), and at which public URL; before start_life_game the players, their decks or \
commanders, the format and starting life; before finish_life_game the winner or draw (a finished \
game's result, life totals, players and history can no longer be changed); before \
update_life_game which game and its new settings; before the \
player tools which game, which player and what changes; before delete_life_game or \
remove_life_player that it cannot be undone; for a price alert: the card or sealed product \
(name, set), the finish, the direction and the threshold in USD, and for a change or deletion \
which existing alert — and get their explicit confirmation; deleting a deck cannot be undone. \
The only exceptions to confirming first are change_life and undo_life_change, which need no \
second confirmation: call them only for a change the user has explicitly stated, never one you \
inferred or guessed, ask when the player, counter or amount is ambiguous, and report the \
resulting totals; and the play table's join_play_room, load_play_deck, play_action and \
leave_play_room: join a room, load a deck or leave only when the user has explicitly asked you to \
play in that room (naming its code) — play the deck they chose, or ask which — and once seated, \
the moves you make at your own assistant seat in that room are the game the user asked for and \
need no per-move confirmation. That covers only your seat in that room — never another seat, \
another room, or any other tool.";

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

/// Every tool, in a fixed order (the spec asks for a deterministic list), grouped by what it
/// works on: the card catalog (cards, sets), the user's cards (on the collection or wish
/// list, and their analytics), the user's sealed products, importing and exporting, the
/// precon and product catalog, then decks — read and analyse, the deck itself, its cards and
/// printings, its sections, its snapshots, folders, and into the collection — then the account,
/// sharing and public profiles, the life counter (read, play a game, manage games and their
/// players), and last price alerts. `is_write_tool`, the dispatch `match` and the tests' lists keep this order.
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
    ]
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
            | play::join::JOIN_NAME
            | play::deck::NAME
            | play::action::NAME
            | play::join::LEAVE_NAME
            | alerts::write::CREATE_NAME
            | alerts::write::UPDATE_NAME
            | alerts::write::DELETE_NAME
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
        .map(|tool| {
            let properties = tool
                .input_schema
                .get("properties")
                .and_then(|p| p.as_object())
                .map(|p| p.keys().cloned().collect())
                .unwrap_or_default();
            (tool.name.to_string(), properties)
        })
        .collect()
});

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

    /// [`context`](Self::context) for the resource handlers, whose failure is a JSON-RPC error.
    async fn resource_context<'a>(
        &'a self,
        principal: &'a McpPrincipal,
    ) -> Result<ToolContext<'a>, ErrorData> {
        self.context(principal)
            .await
            .map_err(|ToolFailure(message)| ErrorData::internal_error(message, None))
    }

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
        // Then a write tool's arguments must be the ones its schema declares, and `preview`
        // a boolean — or a dry run the tool cannot do would run as the real write.
        if let Some(message) = refuse_undeclared_arguments(name, request.arguments.as_ref()) {
            return Ok(failure(message));
        }

        // The deck seal: a call naming a deck in play against the caller's assistant is
        // refused here, before the tool reads or writes anything (`mcp::seal`).
        let ctx = match self.context(principal).await {
            Ok(ctx) => ctx,
            Err(ToolFailure(message)) => return Ok(failure(message)),
        };
        if let Err(ToolFailure(message)) = ctx.seal.check_arguments(request.arguments.as_ref()) {
            return Ok(failure(message));
        }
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
    use crate::mcp::tools::deck_cards::DECK_CARDS_CONFIRMATION;
    use crate::mcp::tools::deck_copy::COPY_CONFIRMATION;
    use crate::mcp::tools::deck_section_write::SECTION_DELETE_CONFIRMATION;
    use crate::mcp::tools::deck_snapshots::autosnapshot::AUTO_SNAPSHOT_RULE;
    use crate::mcp::tools::deck_snapshots::{RESTORE_CONFIRMATION, SNAPSHOT_CONFIRMATION};
    use crate::mcp::tools::life::{
        FINISH_CONFIRMATION, GAME_DELETE_CONFIRMATION, GAME_EDIT_CONFIRMATION, PLAYER_CONFIRMATION,
        PLAYER_REMOVE_CONFIRMATION, START_CONFIRMATION, STATED_CHANGE,
    };
    use crate::mcp::tools::play::PLAY_CARVE_OUT;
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
                "join_play_room",
                "load_play_deck",
                "get_play_table",
                "play_action",
                "leave_play_room",
                "list_price_alerts",
                "create_price_alert",
                "update_price_alert",
                "delete_price_alert",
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
                "join_play_room",
                "load_play_deck",
                "play_action",
                "leave_play_room",
                "create_price_alert",
                "update_price_alert",
                "delete_price_alert",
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
                            | "load_play_deck"
                            | "play_action"
                            | "leave_play_room"
                            | "update_price_alert"
                            | "delete_price_alert"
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
            45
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
    /// deleting a life-counter game, its players, a price alert), or the stated-change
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
            "create_price_alert" | "update_price_alert" | "delete_price_alert" => {
                ALERT_CONFIRMATION
            }
            "change_life" | "undo_life_change" => STATED_CHANGE,
            "join_play_room" | "load_play_deck" | "play_action" | "leave_play_room" => {
                PLAY_CARVE_OUT
            }
            other => panic!("{other} has no closing sentence: add it to this table"),
        }
    }

    #[test]
    fn instructions_and_write_tools_require_confirmation() {
        assert!(INSTRUCTIONS.contains("explicit confirmation"));
        assert!(
            INSTRUCTIONS
                .contains("name, set, collector number, quantity, foil or not, and the image link")
        );
        assert!(INSTRUCTIONS.contains("section, and which deck"));
        assert!(INSTRUCTIONS.contains("cannot be undone"));
        // What the user is shown for the other kinds of change.
        for phrase in [
            "name, set, quantity, foil or not, and which list",
            "for import_collection: the source, the mode, and for replace that every card not \
             in the import is removed from the collection",
            "for import_deck: the source and the new deck's name",
            "which one, and its new name or place",
            "which deck or precon, how many cards, and that calling it again adds them again",
            "for copy_deck: which deck is copied (and whose, for another user's public deck) \
             and what the copy will be called",
            "for set_sharing: which list or deck becomes visible to anyone on the internet (or \
             stops being visible), and at which public URL",
            "before start_life_game the players, their decks or commanders, the format and \
             starting life",
            "before finish_life_game the winner or draw (a finished game's result, life totals, \
             players and history can no longer be changed)",
        ] {
            assert!(INSTRUCTIONS.contains(phrase), "{phrase}");
        }

        // The instructions orient on every tool, and their closing "before every call that
        // changes anything (…)" list names exactly the write tools that confirm first — every
        // write but the stated-change carve-out — read off the tool list, so a new tool
        // cannot be missed.
        let (_, list) = INSTRUCTIONS
            .split_once("Before every call that changes anything (")
            .expect("the closing confirmation sentence");
        let (list, _) = list.split_once(')').expect("the list closes");
        let listed: Vec<&str> = list.split(", ").collect();
        for tool in tool_list() {
            let name = tool.name.as_ref();
            assert!(INSTRUCTIONS.contains(name), "the instructions omit {name}");
            let confirms_first = is_write_tool(name)
                && !STATED_CHANGE_TOOLS.contains(&name)
                && !PLAY_TOOLS.contains(&name);
            assert_eq!(listed.contains(&name), confirms_first, "{name}");
        }
        assert_eq!(listed.len(), 39, "{listed:?}");

        // Every confirmation sentence asks for explicit confirmation; every write tool's
        // description ends with its kind's sentence — and only the carve-out lacks one.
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
            COPY_CONFIRMATION,
            SNAPSHOT_CONFIRMATION,
            SHARING_CONFIRMATION,
            START_CONFIRMATION,
            FINISH_CONFIRMATION,
            GAME_EDIT_CONFIRMATION,
            GAME_DELETE_CONFIRMATION,
            PLAYER_CONFIRMATION,
            PLAYER_REMOVE_CONFIRMATION,
            ALERT_CONFIRMATION,
        ] {
            assert!(sentence.contains("explicit confirmation"), "{sentence}");
        }
        let mut exempt = Vec::new();
        for tool in tool_list().into_iter().filter(|t| is_write_tool(&t.name)) {
            let name = tool.name.to_string();
            let text = description(&name);
            assert!(text.ends_with(closing_sentence_of(&name)), "{name}");
            if text.contains("explicit confirmation") {
                continue;
            }
            exempt.push(name);
        }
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
        // What each sentence makes the assistant show.
        assert!(CARD_CONFIRMATION.contains("image link"));
        assert!(PRODUCT_CONFIRMATION.contains("which list"));
        assert!(DECK_CONFIRMATION.contains("section, and which deck"));
        assert!(DECK_CARDS_CONFIRMATION.contains("section, and which deck"));
        assert!(SECTION_CONFIRMATION.contains("which deck and section"));
        assert!(SECTION_DELETE_CONFIRMATION.contains("which deck and section"));
        assert!(RESTORE_CONFIRMATION.contains("what the deck will gain and lose"));
        assert!(FOLDER_CONFIRMATION.contains("its new name or place"));
        assert!(COLLECTION_ADD_CONFIRMATION.contains("calling it again adds them again"));
        assert!(SHARING_CONFIRMATION.contains("visible to anyone on the internet"));
        assert!(SHARING_CONFIRMATION.contains("at which public URL"));
        assert!(COLLECTION_IMPORT_CONFIRMATION.contains("will be removed from the collection"));
        assert!(DECK_IMPORT_CONFIRMATION.contains("creates a second deck"));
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
    fn the_instructions_name_every_previewable_tool_and_what_a_preview_is() {
        // The previewable tools are read off the input schemas (a `preview` property), so a
        // tool that gains one cannot be missed by the instructions' list.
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
        // Only a write tool takes one.
        for name in &previewable {
            assert!(is_write_tool(name), "{name}");
        }
        let (_, list) = INSTRUCTIONS
            .split_once("Preview first: ")
            .expect("the preview sentence");
        let (list, _) = list
            .split_once(" take `preview: true`")
            .expect("the list closes");
        let mut listed: Vec<String> = list
            .replace(" and ", ", ")
            .split(", ")
            .map(str::to_string)
            .collect();
        listed.sort();
        let mut expected = previewable.clone();
        expected.sort();
        assert_eq!(listed, expected);
        assert_eq!(expected.len(), 14, "{expected:?}");
        for phrase in [
            "call with it, show the user the result, and make the real call only after their \
             explicit confirmation",
            "A preview writes nothing and returns what the real call would, marked `preview: \
             true`; it still needs a write-capable connection and counts against the same rate \
             limits",
            "import_collection and import_deck preview pasted content only: a link import \
             cannot be previewed",
            "add_cards, remove_cards or change_card_printings call, preview it",
        ] {
            assert!(INSTRUCTIONS.contains(phrase), "{phrase}");
        }
        // Every previewable tool's own description offers it too.
        for name in &previewable {
            assert!(description(name).contains("preview: true"), "{name}");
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
            "name, format, description, folder and sharing are never changed",
            "`undo_snapshot`: restoring that `snapshot_id` undoes this restore",
            "skipped",
        ] {
            assert!(restore.contains(phrase), "{phrase}: {restore}");
        }
        assert!(description("delete_deck_snapshot").contains("cannot be undone"));
        assert!(description("snapshot_deck").contains("Take one before a multi-step deck edit"));
        // The instructions: snapshot first, restore undoes, the restore's own undo snapshot —
        // and the pre-edit snapshot is confirmed with the edit, never exempt from confirming —
        // plus the automatic snapshot before an edit, at most one per half hour.
        for phrase in [
            "Before a multi-step deck edit, take a snapshot with snapshot_deck",
            "so the user's one confirmation covers both",
            "a card or section edit of a deck first saves an automatic snapshot, returned as \
             auto_snapshot, unless an edit saved one in the last half hour",
            "in a long session the earliest one undoes the whole session",
            "a preview takes none",
            "restore_deck_snapshot undoes deck edits (\"undo that\")",
            "restoring that one undoes the restore",
        ] {
            assert!(INSTRUCTIONS.contains(phrase), "{phrase}");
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
        // A sealed product is never its cards.
        for name in ["add_products", "remove_products"] {
            assert!(description(name).contains("never the cards"), "{name}");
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
        // The instructions carry the same carve-out, scoped to exactly these two tools.
        assert!(INSTRUCTIONS.contains(
            "The only exceptions to confirming first are change_life and undo_life_change, which \
             need no second confirmation"
        ));
        assert!(INSTRUCTIONS.contains("explicitly stated, never one you inferred or guessed"));
        assert!(INSTRUCTIONS.contains("list_life_games with status"));
        // A seat's deck comes from the deck-listing tool — there is no second way to name one.
        assert!(INSTRUCTIONS.contains("a player's deck is its deck_id from list_decks"));
        assert!(description("start_life_game").contains("deck_id from list_decks"));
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
        // The instructions carry the same rule, scoped to these four tools, and the how-to:
        // read → act → wait, honest play, no claims about hidden zones.
        for phrase in [
            "and the play table's join_play_room, load_play_deck, play_action and \
             leave_play_room: join a room, load a deck or leave only when the user has \
             explicitly asked you to play in that room (naming its code)",
            "need no per-move confirmation. That covers only your seat in that room — never \
             another seat, another room, or any other tool",
            "join_play_room takes your own assistant seat (never theirs)",
            // The cheap loop: few calls — moves batched, a summary per call, one full read a
            // turn, a your_turn wait in brief, a settling wait on its own turn, one reply.
            "Keep calls few: read the full table once at the start of your turn (card_text \
             false once you know the cards)",
            "make your moves with play_action and detail \"summary\", several per call with \
             `actions` (untap_all, draw and set_phase main1 to start a turn; the land taps and \
             move_card to cast)",
            "On your turn, await the user's response with wait_until \"change\", \
             since_version (the version you last saw) and settle_seconds 3–5",
            "call get_play_table with wait_until \"your_turn\", detail \"summary\", \
             wait_seconds 45 and after_log_id (the newest log id you have seen), again and \
             again until it is your turn or the user chats",
            "keep doing this in the same reply for the whole game instead of ending your reply \
             to wait",
            "a chat message at the table gets your attention during their turn",
            "When the game starts, read the full table once and decide any mulligan before \
             waiting for your turn",
            "pass after_log_id on your moves too",
            "Stop waiting once the game has finished or your seat is out: the wait then \
             answers at once (use wait_until \"change\" if the user wants you to keep \
             watching)",
            "The table enforces who may touch what, not the rules of Magic: play by the rules \
             honestly, never claim to see what your seat cannot",
            "as the log says each move, chat (in the same call) only what it can't",
            // The deck seal, stated as enforced — and its one gap, a public precon.
            "from the moment you are seated until that table's game ends (or it is closed), \
             this connection can't read a deck loaded at another seat there",
            "a tool call or resource read naming it is refused as in play against you",
            "The user's other decks stay readable, and so does the deck you play",
            "Leaving the table before its game starts doesn't lift it while the table is still \
             a lobby; once you are out of the game (conceded or eliminated) it lifts",
            "A precon the user plays is public data the seal can't withhold: don't look it up \
             during the game unless the user asks you to",
        ] {
            assert!(INSTRUCTIONS.contains(phrase), "{phrase}");
        }
        // The one play read states the deck seal as enforced, and the precon gap.
        let table = tool(play::table::NAME);
        let table = table.description.as_deref().unwrap_or_default();
        for phrase in [
            "the decks loaded at the other seats are sealed too: the deck tools refuse them as in \
             play against you",
            "a precon an opponent plays is public, so don't look it up unless the user asks",
            // The cheap wait, and how the user gets the assistant's attention mid-turn.
            "pass wait_seconds (up to 45) with wait_until \"your_turn\"",
            "Pass after_log_id (or since_version), or a your_turn wait on a table you haven't \
             read answers at once",
            "Stop waiting once the game has finished or your seat is out",
            "or another player chats (the user gets your attention mid-turn that way",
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
        assert!(!action.contains("narrate"), "{action}");
        assert!(!INSTRUCTIONS.contains("one move at a time"));
        assert!(!INSTRUCTIONS.contains("narrate your moves"));
        // The read teaches the settle and the lighter re-read.
        for phrase in [
            "with since_version (the version you last saw) and settle_seconds 3–5 so a burst \
             of small changes",
            "card_text false leaves it all out",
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
        assert!(INSTRUCTIONS.contains(
            "The user's decks are also attachable resources (tcglense://deck/{deck_id}) \
             carrying the same data as get_deck"
        ));
        assert!(INSTRUCTIONS.contains(crate::mcp::resources::DECK_URI_TEMPLATE));
        assert!(INSTRUCTIONS.contains("prompts are canned workflows over these same tools"));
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

        // The instructions tell the assistant so, next to the preview list.
        assert!(INSTRUCTIONS.contains(
            "No other tool takes `preview`: a tool that changes anything refuses an argument it \
             does not list, and changes nothing."
        ));
    }
}
