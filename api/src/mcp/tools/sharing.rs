//! `get_sharing` / `set_sharing`: what the caller shares publicly, and making one thing
//! public or private — through the sharing toggles' own cores
//! ([`crate::handlers::sharing::visibility`]'s `collection_visibility_for` /
//! `set_collection_visibility_for`, the wish-list twins in
//! [`crate::handlers::sharing::wishlist_visibility`], and the deck toggle's
//! [`crate::handlers::decks::set_deck_visibility_for`], the `GET` / `PUT …/visibility`
//! routes), so every precondition holds as on REST: sharing needs a username first, and a
//! deck is loaded owner-scoped before anything is written ([`load_deck`]).
//!
//! Making something public publishes personal data to anyone on the internet, so
//! `set_sharing` ends with [`SHARING_CONFIRMATION`]: the assistant names exactly what becomes
//! (or stops being) visible, and at which public URL, and gets explicit confirmation first.

use rmcp::model::Tool;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::auth::username::handle_of;
use crate::error::AppError;
use crate::handlers::decks::{load_deck, set_deck_visibility_for, user_decks};
use crate::handlers::sharing::public::public_profile_for;
use crate::handlers::sharing::visibility::{
    collection_visibility_for, set_collection_visibility_for,
};
use crate::handlers::sharing::wishlist_visibility::{
    set_wishlist_visibility_for, wishlist_visibility_for,
};
use crate::handlers::sharing::{SetVisibilityRequest, SetWishlistVisibilityRequest};

use super::{
    ToolContext, ToolFailure, input_schema, read_only, resolve_deck_id, resolve_game, write,
};

pub const GET_NAME: &str = "get_sharing";
pub const SET_NAME: &str = "set_sharing";
/// Most public decks `get_sharing` lists; more sets `decks_truncated`.
pub const MAX_SHARED_DECKS: usize = 100;

/// The sentence `set_sharing`'s description ends with: publishing is a power over personal
/// data, so the user hears exactly what becomes visible to anyone (or stops being), and
/// where, and confirms it first.
pub const SHARING_CONFIRMATION: &str = "Only call this after telling the user exactly what \
     will change — which list or deck becomes visible to anyone on the internet (or stops \
     being visible), and at which public URL — and getting their explicit confirmation.";

/// What `get_sharing` reports for a user with no username: the REST toggles' own `409`
/// precondition, stated before they try.
pub const NO_USERNAME: &str = "The user has no username yet, so nothing can be made public: \
     sharing needs a username first (the public links are addressed by it). They can choose \
     one in TCGLense's account settings.";

/// What a public page shows once it is shared.
const PUBLIC_NOTE: &str = "Visible to anyone on the internet at `url`, without signing in; \
     it updates live as the list or deck changes.";
const PRIVATE_NOTE: &str = "Private: only the user can see it. Anything someone already saw \
     or copied while it was public is not taken back.";

/// What `set_sharing` changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
#[serde(rename_all = "lowercase")]
pub enum SharingTarget {
    /// The collection (cards and sealed products held) for the game.
    Collection,
    /// The wish list (cards and sealed products wanted) for the game.
    Wishlist,
    /// One deck (its whole list, sections, maybeboard and analysis); needs `deck_id`.
    Deck,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct GetSharingInput {
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct SetSharingInput {
    /// What to share or stop sharing: "collection", "wishlist" or "deck".
    pub target: SharingTarget,
    /// true makes it public (visible to anyone on the internet); false makes it private.
    pub public: bool,
    /// With target "deck": the deck's `deck_id`, from list_decks. Not allowed otherwise.
    #[schemars(range(min = 1))]
    #[serde(default)]
    #[schemars(with = "i64")]
    pub deck_id: Option<i64>,
    /// Game id. Defaults to "mtg" (Magic: The Gathering), currently the only game.
    #[serde(default)]
    #[schemars(with = "String")]
    pub game: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct GetSharingOutput {
    pub game: String,
    /// The user's public handle (`null` until they choose a username).
    pub handle: Option<String>,
    /// An absolute link to their public profile (`null` without a handle).
    pub profile_url: Option<String>,
    /// Whether that profile page is visible to anyone: it is while anything — in any game —
    /// is public, and is a not-found otherwise.
    pub profile_public: bool,
    pub collection: SharedList,
    pub wishlist: SharedList,
    /// The user's public decks in the game, most recently updated first (up to 100).
    pub public_decks: Vec<SharedDeck>,
    /// How many of the user's decks in the game are public in all.
    pub public_deck_count: usize,
    /// Whether more decks are public than were listed.
    pub decks_truncated: bool,
    /// Why nothing can be shared yet (no username), else `null`.
    pub note: Option<&'static str>,
}

/// The sharing state of the collection or the wish list.
#[derive(Debug, Serialize)]
pub struct SharedList {
    pub public: bool,
    /// The absolute public link while it is public, else `null`.
    pub url: Option<String>,
}

/// One public deck.
#[derive(Debug, Serialize)]
pub struct SharedDeck {
    pub deck_id: i32,
    pub name: String,
    pub format: Option<String>,
    /// The absolute public link (`null` without a handle).
    pub url: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct SetSharingOutput {
    pub target: SharingTarget,
    /// The resulting state: true is visible to anyone on the internet.
    pub public: bool,
    /// The deck changed (target "deck" only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deck: Option<SharedDeck>,
    /// The user's public handle.
    pub handle: Option<String>,
    /// The absolute public link serving it now (`null` once private).
    pub url: Option<String>,
    /// What the result means.
    pub note: &'static str,
}

pub fn get_tool() -> Tool {
    Tool::new(
        GET_NAME,
        "What the user currently shares publicly for the game: whether their collection and \
         their wish list are public (each with its public link), which of their decks are \
         public (up to 100, with `public_deck_count` in all), their public handle and \
         profile link, and whether the profile is visible. Sharing needs a username: \
         without one, `handle` is null and `note` says so. set_sharing changes any of it; \
         get_public_profile reads another player's.",
        input_schema::<GetSharingInput>(),
    )
    .with_title("Get sharing")
    .with_annotations(read_only("Get sharing"))
}

pub fn set_tool() -> Tool {
    Tool::new(
        SET_NAME,
        format!(
            "Make one thing public or private: `target` \"collection\" (every card and sealed \
             product held, with counts and values), \"wishlist\" (every card and sealed \
             product wanted) or \"deck\" (one deck — its whole list, sections, maybeboard and \
             analysis; pass its `deck_id` from list_decks), and `public` true or false. A \
             public list or deck is visible to anyone on the internet, without signing in, at \
             the returned `url` under the user's handle, and appears on their public profile; \
             making it private hides it again, but anything already seen or copied is not \
             taken back. Making something public needs a username first (refused, nothing \
             changed, without one — the user chooses one in TCGLense's account settings). \
             get_sharing reads the current state. {SHARING_CONFIRMATION}"
        ),
        input_schema::<SetSharingInput>(),
    )
    .with_title("Set sharing")
    // A flag overwrite, like `update_deck`'s: and once something is public, what was seen
    // cannot be taken back.
    .with_annotations(write("Set sharing", true))
}

pub async fn get(
    ctx: &ToolContext<'_>,
    input: GetSharingInput,
) -> Result<GetSharingOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let user = &ctx.principal.user;

    let collection = collection_visibility_for(ctx.state, user, &game).await?;
    let wishlist = wishlist_visibility_for(ctx.state, user, &game).await?;
    let handle = handle_of(user);
    // The profile is visible exactly when the public profile read resolves.
    let profile_public = match &handle {
        Some(handle) => match public_profile_for(ctx.state, handle).await {
            Ok(_) => true,
            Err(AppError::NotFound(_)) => false,
            Err(other) => return Err(other.into()),
        },
        None => false,
    };
    // A list's public link, while it is public.
    let list_url = |public: bool, wishlist: bool| {
        handle.as_deref().filter(|_| public).map(|handle| {
            if wishlist {
                ctx.links.public_wishlist_page(handle, &game)
            } else {
                ctx.links.public_collection_page(handle, &game)
            }
        })
    };

    let public: Vec<_> = user_decks(ctx.state, user.id, &game, None)
        .await?
        .into_iter()
        .filter(|deck| deck.is_public)
        .collect();
    let public_deck_count = public.len();
    let public_decks = public
        .into_iter()
        .take(MAX_SHARED_DECKS)
        .map(|deck| SharedDeck {
            url: handle
                .as_deref()
                .map(|handle| ctx.links.public_deck_page(handle, deck.id)),
            deck_id: deck.id,
            name: deck.name,
            format: deck.format,
        })
        .collect();

    Ok(GetSharingOutput {
        collection: SharedList {
            public: collection.public,
            url: list_url(collection.public, false),
        },
        wishlist: SharedList {
            public: wishlist.public,
            url: list_url(wishlist.public, true),
        },
        profile_url: handle
            .as_deref()
            .map(|handle| ctx.links.public_profile_page(handle)),
        note: handle.is_none().then_some(NO_USERNAME),
        handle,
        profile_public,
        public_decks,
        public_deck_count,
        decks_truncated: public_deck_count > MAX_SHARED_DECKS,
        game,
    })
}

/// The deck a call addresses: required for target "deck", refused for the others.
fn target_deck(input: &SetSharingInput) -> Result<Option<i32>, ToolFailure> {
    match (input.target, input.deck_id) {
        (SharingTarget::Deck, Some(id)) => resolve_deck_id(id).map(Some),
        (SharingTarget::Deck, None) => Err(ToolFailure::new(
            "target \"deck\" needs a deck_id (from list_decks)",
        )),
        (_, Some(_)) => Err(ToolFailure::new(
            "deck_id only goes with target \"deck\"; the collection and the wish list are \
             shared as a whole",
        )),
        (_, None) => Ok(None),
    }
}

/// A core's refusal as the tool reports it: the username precondition says where to fix it.
fn refusal(error: AppError) -> ToolFailure {
    match error {
        AppError::Conflict(message) => ToolFailure::new(format!(
            "{message}: the user can choose one in TCGLense's account settings; nothing was \
             changed"
        )),
        other => other.into(),
    }
}

pub async fn set(
    ctx: &ToolContext<'_>,
    input: SetSharingInput,
) -> Result<SetSharingOutput, ToolFailure> {
    let game = resolve_game(input.game.as_deref())?;
    let deck_id = target_deck(&input)?;
    let user = &ctx.principal.user;

    let (public, handle, deck) = match deck_id {
        None if input.target == SharingTarget::Wishlist => {
            let request = SetWishlistVisibilityRequest {
                public: Some(input.public),
            };
            let state = set_wishlist_visibility_for(ctx.state, user, &game, request)
                .await
                .map_err(refusal)?;
            (state.public, state.handle, None)
        }
        None => {
            let request = SetVisibilityRequest {
                public: Some(input.public),
                show_value_chart: None,
                show_movers: None,
            };
            let state = set_collection_visibility_for(ctx.state, user, &game, request)
                .await
                .map_err(refusal)?;
            (state.public, state.handle, None)
        }
        Some(deck_id) => {
            // Owner-scoped first: a foreign or unknown deck is "deck not found", before the
            // username check and before anything is written.
            let deck = load_deck(ctx.state, user.id, &game, deck_id).await?;
            let (name, format) = (deck.name.clone(), deck.format.clone());
            let state = set_deck_visibility_for(ctx.state, user, deck, input.public)
                .await
                .map_err(refusal)?;
            let shared = SharedDeck {
                deck_id,
                name,
                format,
                url: None,
            };
            (state.public, state.handle, Some(shared))
        }
    };

    // The public link serving it now — none once it is private.
    let url = handle
        .as_deref()
        .filter(|_| public)
        .map(|handle| match deck_id {
            Some(deck_id) => ctx.links.public_deck_page(handle, deck_id),
            None if input.target == SharingTarget::Wishlist => {
                ctx.links.public_wishlist_page(handle, &game)
            }
            None => ctx.links.public_collection_page(handle, &game),
        });
    Ok(SetSharingOutput {
        target: input.target,
        public,
        deck: deck.map(|deck| SharedDeck {
            url: url.clone(),
            ..deck
        }),
        handle,
        url,
        note: if public { PUBLIC_NOTE } else { PRIVATE_NOTE },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(target: SharingTarget, deck_id: Option<i64>) -> SetSharingInput {
        SetSharingInput {
            target,
            public: true,
            deck_id,
            game: None,
        }
    }

    #[test]
    fn a_deck_target_needs_a_deck_id_and_only_it_takes_one() {
        assert_eq!(
            target_deck(&input(SharingTarget::Deck, Some(7))).ok(),
            Some(Some(7))
        );
        let missing = target_deck(&input(SharingTarget::Deck, None)).expect_err("missing");
        assert!(missing.0.contains("needs a deck_id"), "{}", missing.0);
        assert!(target_deck(&input(SharingTarget::Deck, Some(0))).is_err());
        for target in [SharingTarget::Collection, SharingTarget::Wishlist] {
            assert_eq!(target_deck(&input(target, None)).ok(), Some(None));
            let extra = target_deck(&input(target, Some(7))).expect_err("deck_id");
            assert!(extra.0.contains("only goes with target"), "{}", extra.0);
        }
    }

    #[test]
    fn the_username_refusal_says_where_to_fix_it_and_that_nothing_changed() {
        let failure = refusal(AppError::Conflict(
            "set a username before making a deck public".into(),
        ));
        assert!(
            failure
                .0
                .starts_with("set a username before making a deck public")
        );
        assert!(failure.0.contains("account settings"));
        assert!(failure.0.contains("nothing was changed"));
        assert_eq!(
            refusal(AppError::NotFound("deck not found".into())).0,
            "deck not found"
        );
    }

    #[test]
    fn the_confirmation_names_the_audience_and_the_url() {
        assert!(SHARING_CONFIRMATION.contains("explicit confirmation"));
        assert!(SHARING_CONFIRMATION.contains("anyone on the internet"));
        assert!(SHARING_CONFIRMATION.contains("public URL"));
        assert!(SHARING_CONFIRMATION.contains("stops being visible"));
        let description = set_tool().description.unwrap_or_default().to_string();
        assert!(description.ends_with(SHARING_CONFIRMATION));
        assert!(description.contains("needs a username first"));
        assert!(NO_USERNAME.contains("username"));
    }

    #[test]
    fn the_target_reads_as_its_wire_name() {
        let parsed: SetSharingInput =
            serde_json::from_value(serde_json::json!({ "target": "wishlist", "public": false }))
                .expect("parses");
        assert_eq!(parsed.target, SharingTarget::Wishlist);
        assert!(
            serde_json::from_value::<SetSharingInput>(
                serde_json::json!({ "target": "profile", "public": true })
            )
            .is_err()
        );
    }
}
