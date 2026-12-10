//! `search_oracle_tags`: map the role a user asks for ("ramp", "removal", "card draw",
//! "board wipe") to Scryfall Tagger oracle-tag slugs — community labels for what a card
//! *does* — through the `q` lookup core behind `GET /api/games/{game}/oracle-tags`
//! ([`crate::handlers::catalog::search_oracle_tags`]).
//!
//! The twin of `search_art_tags` over the same engine ([`super::tag_lookup`]): the
//! vocabulary step, after which the cards come from `search_cards` (`filter`) or
//! `list_holdings` (`query`) with `otag:<slug>`. Read-only, over the public catalog.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;

use super::tag_lookup::{self, TagLookupOutput, TagVocabulary};
use super::{ToolContext, ToolFailure, input_schema, read_only};

pub const NAME: &str = "search_oracle_tags";

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct SearchOracleTagsInput {
    /// One word or short phrase per role or function (1–20), e.g. ["ramp", "removal",
    /// "draw", "wipe"]. Each matches tags whose slug or label contains it,
    /// case-insensitively; an empty `tags` list means try a shorter or different word, not
    /// that no card fills the role.
    #[schemars(length(min = 1, max = 20), inner(length(min = 1, max = 100)))]
    pub queries: Vec<String>,
    /// Most tags to return per query (1–25, default 10).
    #[schemars(range(min = 1, max = 25))]
    #[serde(default)]
    #[schemars(with = "u8")]
    pub limit: Option<u8>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

pub fn tool() -> Tool {
    Tool::new(
        NAME,
        "Look up Scryfall Tagger oracle tags — community labels for what a card does, its \
         function or role in a deck (ramp, removal, card draw, board wipe, counterspell, \
         mana rock …) — so you can find cards for a role. Tag slugs cannot be guessed, so look \
         them up here first: pass one word or short phrase per role (up to 20 queries); each \
         returns up to `limit` tags whose slug or label contains it, starts-with matches \
         first, then the most common. `count` is how many distinct cards (not printings) \
         carry the tag. Then filter search_cards' `filter` or list_holdings' `query` (the \
         user's own cards) with `otag:<slug>` (aliases `function:`, `oracletag:`), combined \
         with other terms, e.g. `otag:ramp id<=bg usd<2`. A parent tag includes its \
         children (`otag:removal` also matches cards tagged spot-removal); an unknown tag \
         matches nothing rather than erroring, so an empty answer may mean a misspelt slug.",
        input_schema::<SearchOracleTagsInput>(),
    )
    .with_title("Search oracle tags")
    .with_annotations(read_only("Search oracle tags"))
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: SearchOracleTagsInput,
) -> Result<TagLookupOutput, ToolFailure> {
    tag_lookup::run(
        ctx,
        TagVocabulary::Oracle,
        input.game.as_deref(),
        &input.queries,
        input.limit,
    )
    .await
}
