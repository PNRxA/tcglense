//! `search_art_tags`: map the words a user describes a card's artwork with ("the one with a
//! squirrel holding a sword") to Scryfall Tagger art-tag slugs, through the `q` lookup core
//! behind `GET /api/games/{game}/art-tags` ([`crate::handlers::catalog::search_art_tags`]).
//!
//! An assistant cannot guess Tagger's slugs, so this is the vocabulary step; the cards come
//! from `search_cards` with the chosen slugs as `art:<slug>` in its `filter` (the listing's
//! own grammar). Read-only, over the public catalog. The caps, result shape and run are the
//! engine it shares with `search_oracle_tags` ([`super::tag_lookup`]).

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;

use super::tag_lookup::{self, TagLookupOutput, TagVocabulary};
use super::{ToolContext, ToolFailure, input_schema, read_only};

pub const NAME: &str = "search_art_tags";

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct SearchArtTagsInput {
    /// One word or short phrase per thing depicted in the artwork (1–20), e.g. ["squirrel",
    /// "sword"]. Use singular base words ("squirrel", not "squirrels"): each matches tags
    /// whose slug or label contains it, case-insensitively, and tags are singular. An empty
    /// `tags` list means try a shorter or singular form, not that no such art exists.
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
        "Look up Scryfall Tagger art tags — community labels for what a card's artwork \
         depicts (creatures, objects, scenes, colours) — so you can find a card the user \
         describes by its art. Pass one word or short phrase per thing in the artwork (up to \
         20 queries); each returns up to `limit` tags whose slug or label contains it, \
         starts-with matches first, then the most common. `count` is how many distinct \
         artworks carry the tag. Use singular base words (\"squirrel\", not \"squirrels\"; \
         \"sword\", not \"swords\"): tags are singular and matching is by substring, so an \
         empty `tags` list for a query means try a shorter or singular form, not that no such \
         art exists. Then use a returned slug as `art:<slug>` in search_cards' `filter` \
         (several `art:` terms = all must be depicted; tags are hierarchy-expanded, so \
         `art:animal` also matches artworks tagged squirrel; a multi-faced card is matched \
         by its front-face art only).",
        input_schema::<SearchArtTagsInput>(),
    )
    .with_title("Search art tags")
    .with_annotations(read_only("Search art tags"))
}

pub async fn run(
    ctx: &ToolContext<'_>,
    input: SearchArtTagsInput,
) -> Result<TagLookupOutput, ToolFailure> {
    tag_lookup::run(
        ctx,
        TagVocabulary::Art,
        input.game.as_deref(),
        &input.queries,
        input.limit,
    )
    .await
}
