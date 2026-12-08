//! `list_deck_folders` / `create_deck_folder` / `rename_deck_folder` / `delete_deck_folder`
//! / `move_deck_to_folder`: the folders that organise the user's decks, through the deck
//! page's folder cores ([`list_folders_for`], [`create_folder_for`], [`rename_folder_for`],
//! [`delete_folder_for`]) and the REST folder move's core ([`set_deck_folder`]).
//!
//! A folder is addressed by its `folder_id` (range-checked like a `deck_id`); one that is
//! not the caller's, another game's or unknown is the same `"folder not found"`, and a deck
//! that is not the caller's is the deck tools' one `"deck not found"` ([`load_deck`], before
//! the folder is looked at) — never an existence oracle. The four writes are write tools:
//! `server.rs`'s dispatch refuses them for a read-only credential before they run.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::handlers::decks::{
    DeckFolderResponse, create_folder_for, delete_folder_for, list_folders_for, load_deck,
    rename_folder_for, set_deck_folder,
};

use super::decks::DeckSummary;
use super::{
    FOLDER_CONFIRMATION, ToolContext, ToolFailure, check_len, input_schema, read_only,
    resolve_deck_id, resolve_folder_id, resolve_game, write,
};

pub const LIST_NAME: &str = "list_deck_folders";
pub const CREATE_NAME: &str = "create_deck_folder";
pub const RENAME_NAME: &str = "rename_deck_folder";
pub const DELETE_NAME: &str = "delete_deck_folder";
pub const MOVE_NAME: &str = "move_deck_to_folder";
/// Longest folder name, in characters (after trimming) — the deck page's folder rule
/// (`handlers::decks`'s `MAX_FOLDER_NAME`, which the core enforces again).
pub const MAX_FOLDER_CHARS: usize = 100;

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct ListDeckFoldersInput {
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct CreateDeckFolderInput {
    /// The folder's name (1–100 characters), unique among the user's folders.
    #[schemars(length(min = 1, max = 100))]
    pub name: String,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct RenameDeckFolderInput {
    /// The folder's `folder_id`, as returned by list_deck_folders.
    #[schemars(range(min = 1))]
    pub folder_id: i64,
    /// The new name (1–100 characters), unique among the user's folders.
    #[schemars(length(min = 1, max = 100))]
    pub name: String,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct DeleteDeckFolderInput {
    /// The folder's `folder_id`, as returned by list_deck_folders.
    #[schemars(range(min = 1))]
    pub folder_id: i64,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct MoveDeckToFolderInput {
    /// The deck's `deck_id`, as returned by list_decks.
    #[schemars(range(min = 1))]
    pub deck_id: i64,
    /// The folder to file the deck under (a `folder_id` from list_deck_folders). Omitted =
    /// take the deck out of its folder.
    #[schemars(range(min = 1))]
    #[serde(default)]
    #[schemars(with = "i64")]
    pub folder_id: Option<i64>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

/// One of the user's deck folders.
#[derive(Debug, Serialize)]
pub struct FolderSummary {
    /// The id the other folder tools (and create_deck / move_deck_to_folder) take.
    pub folder_id: i32,
    pub name: String,
    /// Decks filed under the folder.
    pub deck_count: i64,
}

impl From<DeckFolderResponse> for FolderSummary {
    fn from(folder: DeckFolderResponse) -> Self {
        Self {
            folder_id: folder.id,
            name: folder.name,
            deck_count: folder.deck_count,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ListDeckFoldersOutput {
    /// Alphabetical by name.
    pub folders: Vec<FolderSummary>,
}

#[derive(Debug, Serialize)]
pub struct DeleteDeckFolderOutput {
    pub deleted: DeletedFolder,
}

#[derive(Debug, Serialize)]
pub struct DeletedFolder {
    pub folder_id: i32,
    pub name: String,
    /// Decks that were in the folder: kept, and now in no folder.
    pub decks_unfiled: i64,
}

pub fn list_tool() -> Tool {
    Tool::new(
        LIST_NAME,
        "List the user's deck folders, alphabetical: each folder's `folder_id`, name and how \
         many decks are filed under it. A deck's `folder_id` (list_decks, get_deck) names the \
         folder it is in; `null` means it is in none. Use a `folder_id` with create_deck, \
         move_deck_to_folder and the folder write tools.",
        input_schema::<ListDeckFoldersInput>(),
    )
    .with_title("List deck folders")
    .with_annotations(read_only("List deck folders"))
}

pub fn create_tool() -> Tool {
    Tool::new(
        CREATE_NAME,
        format!(
            "Create a folder to organise the user's decks. Its name must be unique among their \
             folders (up to 100 characters). Returns the new folder; file decks under it with \
             move_deck_to_folder (or create_deck's `folder_id`). {FOLDER_CONFIRMATION}"
        ),
        input_schema::<CreateDeckFolderInput>(),
    )
    .with_title("Create deck folder")
    .with_annotations(write("Create deck folder", false))
}

pub fn rename_tool() -> Tool {
    Tool::new(
        RENAME_NAME,
        format!(
            "Rename one of the user's deck folders. The new name must be unique among their \
             folders (up to 100 characters); the folder's decks stay in it. Returns the folder \
             as stored. {FOLDER_CONFIRMATION}"
        ),
        input_schema::<RenameDeckFolderInput>(),
    )
    .with_title("Rename deck folder")
    .with_annotations(write("Rename deck folder", true))
}

pub fn delete_tool() -> Tool {
    Tool::new(
        DELETE_NAME,
        format!(
            "Delete one of the user's deck folders. The folder's decks are kept, never \
             deleted: they become unfiled (in no folder). Returns the deleted folder's name \
             and how many decks were unfiled. {FOLDER_CONFIRMATION}"
        ),
        input_schema::<DeleteDeckFolderInput>(),
    )
    .with_title("Delete deck folder")
    .with_annotations(write("Delete deck folder", true))
}

pub fn move_tool() -> Tool {
    Tool::new(
        MOVE_NAME,
        format!(
            "File one of the user's decks under one of their folders (`folder_id`, from \
             list_deck_folders), or omit `folder_id` to take the deck out of its folder. A \
             deck is in at most one folder, so this replaces the one it was in; its cards are \
             untouched. Returns the deck, with its new `folder_id`. {FOLDER_CONFIRMATION}"
        ),
        input_schema::<MoveDeckToFolderInput>(),
    )
    .with_title("Move deck to folder")
    .with_annotations(write("Move deck to folder", false))
}

/// A folder name argument, trimmed and length-checked (blank is left to the core's rule).
fn folder_name(name: &str) -> Result<&str, ToolFailure> {
    let name = name.trim();
    check_len("name", name, MAX_FOLDER_CHARS)?;
    Ok(name)
}

pub async fn list(
    ctx: &ToolContext<'_>,
    input: ListDeckFoldersInput,
) -> Result<ListDeckFoldersOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let folders = list_folders_for(ctx.state, ctx.principal.user.id, &game).await?;
    Ok(ListDeckFoldersOutput {
        folders: folders.into_iter().map(FolderSummary::from).collect(),
    })
}

pub async fn create(
    ctx: &ToolContext<'_>,
    input: CreateDeckFolderInput,
) -> Result<FolderSummary, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let name = folder_name(&input.name)?;
    let folder = create_folder_for(ctx.state, ctx.principal.user.id, &game, name).await?;
    Ok(folder.into())
}

pub async fn rename(
    ctx: &ToolContext<'_>,
    input: RenameDeckFolderInput,
) -> Result<FolderSummary, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let folder_id = resolve_folder_id(input.folder_id)?;
    let name = folder_name(&input.name)?;
    let folder =
        rename_folder_for(ctx.state, ctx.principal.user.id, &game, folder_id, name).await?;
    Ok(folder.into())
}

pub async fn delete(
    ctx: &ToolContext<'_>,
    input: DeleteDeckFolderInput,
) -> Result<DeleteDeckFolderOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let folder_id = resolve_folder_id(input.folder_id)?;
    let user_id = ctx.principal.user.id;
    // Read before the delete, for the answer: the caller's own folders only, so a folder
    // that is not theirs is the core's own "folder not found".
    let Some(folder) = list_folders_for(ctx.state, user_id, &game)
        .await?
        .into_iter()
        .find(|f| f.id == folder_id)
    else {
        return Err(AppError::NotFound("folder not found".to_string()).into());
    };
    delete_folder_for(ctx.state, user_id, &game, folder_id).await?;
    Ok(DeleteDeckFolderOutput {
        deleted: DeletedFolder {
            folder_id: folder.id,
            name: folder.name,
            decks_unfiled: folder.deck_count,
        },
    })
}

pub async fn move_deck(
    ctx: &ToolContext<'_>,
    input: MoveDeckToFolderInput,
) -> Result<DeckSummary, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let deck_id = resolve_deck_id(input.deck_id)?;
    let folder_id = input.folder_id.map(resolve_folder_id).transpose()?;
    // The deck first: someone else's deck is "deck not found" whatever the folder.
    let deck = load_deck(ctx.state, ctx.principal.user.id, &game, deck_id).await?;
    let moved = set_deck_folder(ctx.state, deck, folder_id).await?;
    DeckSummary::of(ctx, &moved).await
}
