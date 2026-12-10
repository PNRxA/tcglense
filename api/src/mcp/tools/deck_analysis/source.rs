//! What `get_deck_analysis` analyses — one of the caller's decks, a published precon, or
//! another user's public deck — and the kinds each supports, both decided from the arguments
//! alone (no DB work, so a malformed call is refused before the rate charge); then the one
//! dispatch per source onto the very cores its REST mirror runs:
//!
//! * **own deck** — the `owned_deck_*` cores behind `/api/decks/{game}/{id}/<kind>` (each
//!   runs `load_deck`: another user's, another game's or unknown is `"deck not found"`);
//! * **precon** — the `precon_*_for` cores behind `/api/games/{game}/precons/{slug}/<kind>`
//!   (an unknown slug is their `"preconstructed deck not found"`);
//! * **public deck** — `public_handle::public_deck` (`load_public_deck`, the
//!   `/api/u/{handle}/decks/{id}` gate: an unknown handle and a private or absent deck are one
//!   `"deck not found"`, held to the game), then the
//!   `public_deck_*_for` cores behind its `/<kind>` routes. A public deck of another game is
//!   the same not-found, as every other deck tool answers.
//!
//! Each source supports exactly the kinds its REST surface exposes: a precon has no
//! `pricing` and no `suggestions` route, a public deck no `suggestions` (it reads the
//! *caller's* collection, which is why REST never mirrors it).
//!
//! Every input a kind's REST read takes is forwarded: "stats" its `card`, `cards_seen` and
//! `sections`; "odds" its `conditions` (structured here, the core's own condition type — REST
//! spells the same thing in its query-string grammar), `cards_seen` and `sections`; "goldfish" its `seed`, `mulligans`, `bottom`, `draws`, `opening` and
//! `sections`. `sections` arrives as names and is resolved to the ids REST takes by
//! [`AnalysisSections`] — for a deck only after the deck is proven readable (the own deck's
//! `load_deck`, the public share's gate), so an unknown name never lists another user's
//! sections.

use crate::handlers::decks::{
    GoldfishParams, OddsRequest, StatsParams, load_deck, owned_deck_bracket, owned_deck_combos,
    owned_deck_goldfish, owned_deck_legality, owned_deck_mana, owned_deck_odds, owned_deck_pricing,
    owned_deck_roles, owned_deck_stats, owned_deck_suggestions_body, owned_deck_tokens,
};
use crate::handlers::precons::{
    precon_bracket_for, precon_combos_for, precon_goldfish_for, precon_legality_for,
    precon_mana_for, precon_odds_for, precon_roles_for, precon_stats_for, precon_tokens_for,
};
use crate::handlers::sharing::decks::{
    public_deck_bracket_for, public_deck_combos_for, public_deck_goldfish_for,
    public_deck_legality_for, public_deck_mana_for, public_deck_odds_for, public_deck_pricing_for,
    public_deck_roles_for, public_deck_stats_for, public_deck_tokens_for,
};
use crate::mcp::tools::precons::MAX_SLUG_CHARS;
use crate::mcp::tools::public_handle::{public_deck, public_handle};
use crate::mcp::tools::{ToolContext, ToolFailure, check_len, resolve_deck_id, trimmed};

use super::sections::AnalysisSections;
use super::{AnalysisKind, AnalysisResult, GetDeckAnalysisInput, KindInputs};
use super::{cards, project, suggestions};

/// What a call analyses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Source<'a> {
    /// One of the caller's decks.
    Own(i32),
    /// A published precon, by slug.
    Precon(&'a str),
    /// Another user's public deck (or the caller's own, through its public share).
    Public { handle: &'a str, deck_id: i32 },
}

/// The refusal for any combination that is not exactly one source.
const ONE_SOURCE: &str = "give exactly one source: deck_id (one of the user's decks), deck_id \
     with handle (that user's public deck) or precon (a precon slug from search_precons)";

/// Every kind, in the order the description lists them.
const ALL_KINDS: [AnalysisKind; 11] = [
    AnalysisKind::Stats,
    AnalysisKind::Odds,
    AnalysisKind::Legality,
    AnalysisKind::Mana,
    AnalysisKind::Roles,
    AnalysisKind::Bracket,
    AnalysisKind::Tokens,
    AnalysisKind::Combos,
    AnalysisKind::Pricing,
    AnalysisKind::Suggestions,
    AnalysisKind::Goldfish,
];

/// Exactly one source, range- and length-checked — no DB work. A blank `handle` / `precon`
/// counts as absent (some clients send `""` for an unfilled optional).
pub(super) fn source(input: &GetDeckAnalysisInput) -> Result<Source<'_>, ToolFailure> {
    let handle = public_handle(input.handle.as_deref())?;
    let precon = trimmed(input.precon.as_deref());
    match (input.deck_id, handle, precon) {
        (Some(deck_id), None, None) => Ok(Source::Own(resolve_deck_id(deck_id)?)),
        (Some(deck_id), Some(handle), None) => Ok(Source::Public {
            handle,
            deck_id: resolve_deck_id(deck_id)?,
        }),
        (None, None, Some(slug)) => {
            check_len("precon", slug, MAX_SLUG_CHARS)?;
            Ok(Source::Precon(slug))
        }
        (None, Some(_), None) => Err(ToolFailure::new(
            "handle names whose public deck to analyse: give that deck's deck_id with it",
        )),
        _ => Err(ToolFailure::new(ONE_SOURCE)),
    }
}

impl Source<'_> {
    fn label(self) -> &'static str {
        match self {
            Self::Own(_) => "one of the user's decks",
            Self::Precon(_) => "a precon",
            Self::Public { .. } => "a public deck",
        }
    }

    /// Whether this source has `kind` — exactly the kinds its REST surface exposes.
    pub(super) fn supports(self, kind: AnalysisKind) -> bool {
        match self {
            Self::Own(_) => true,
            Self::Precon(_) => !matches!(kind, AnalysisKind::Pricing | AnalysisKind::Suggestions),
            Self::Public { .. } => kind != AnalysisKind::Suggestions,
        }
    }

    /// Refuse a kind this source does not have, naming the ones it does.
    pub(super) fn check_kind(self, kind: AnalysisKind) -> Result<(), ToolFailure> {
        if self.supports(kind) {
            Ok(())
        } else {
            Err(self.unsupported(kind))
        }
    }

    /// The refusal for a kind this source does not have: why, and the kinds it does have.
    fn unsupported(self, kind: AnalysisKind) -> ToolFailure {
        let why = match (kind, self) {
            (AnalysisKind::Suggestions, _) => {
                "is only for the user's own decks (it ranks cards in the user's own collection \
                 for a deck of theirs)"
            }
            (AnalysisKind::Pricing, Self::Precon(_)) => {
                "is not available for a precon (get_precon has its estimated value)"
            }
            _ => "is not available here",
        };
        let supported: Vec<&str> = ALL_KINDS
            .iter()
            .filter(|k| self.supports(**k))
            .map(|k| k.as_str())
            .collect();
        ToolFailure::new(format!(
            "kind \"{}\" {why}; for {} use one of: {}",
            kind.as_str(),
            self.label(),
            supported.join(", ")
        ))
    }
}

/// The stats read's parameters; `library` is the resolved `sections` (`None` = default).
fn stats_params(inputs: &KindInputs, library: Option<String>) -> StatsParams {
    StatsParams {
        sections: library,
        card: inputs.card.clone(),
        cards_seen: inputs.cards_seen,
    }
}

/// The odds read's request; `library` is the resolved `sections` (`None` = default). The
/// conditions were validated by `kind_inputs`, and the core validates them again.
fn odds_request(inputs: &KindInputs, library: Option<String>) -> OddsRequest {
    OddsRequest {
        conditions: inputs.conditions.clone(),
        sections: library,
        cards_seen: inputs.cards_seen,
    }
}

/// The goldfish read's parameters — every one REST takes; `library` is the resolved
/// `sections` (`None` = default).
fn goldfish_params(inputs: &KindInputs, library: Option<String>) -> GoldfishParams {
    GoldfishParams {
        seed: inputs.seed,
        mulligans: inputs.mulligans,
        bottom: (!inputs.bottom.is_empty()).then(|| inputs.bottom.join(",")),
        draws: inputs.draws,
        opening: inputs.opening,
        sections: library,
    }
}

/// One of the caller's decks' sections, for `sections`: `load_deck` first, so a deck that
/// is not the caller's is the core's own "deck not found", never a list of its sections.
async fn own_sections(
    ctx: &ToolContext<'_>,
    game: &str,
    deck_id: i32,
) -> Result<AnalysisSections, ToolFailure> {
    let deck = load_deck(ctx.state, ctx.principal.user.id, game, deck_id).await?;
    AnalysisSections::of_deck(ctx.state, deck.id).await
}

/// One of the caller's decks, through the `owned_deck_*` cores (each `load_deck`s first).
pub(super) async fn own(
    ctx: &ToolContext<'_>,
    game: &str,
    deck_id: i32,
    kind: AnalysisKind,
    inputs: &KindInputs,
) -> Result<AnalysisResult, ToolFailure> {
    let (state, user_id) = (ctx.state, ctx.principal.user.id);
    Ok(match kind {
        AnalysisKind::Stats => {
            let sections = own_sections(ctx, game, deck_id).await?;
            let params = stats_params(inputs, sections.resolve(&inputs.sections)?);
            AnalysisResult::Stats(project::stats(
                owned_deck_stats(state, user_id, game, deck_id, &params).await?,
                inputs.card.as_deref(),
                &sections,
            ))
        }
        AnalysisKind::Odds => {
            let sections = own_sections(ctx, game, deck_id).await?;
            let request = odds_request(inputs, sections.resolve(&inputs.sections)?);
            AnalysisResult::Odds(project::odds(
                owned_deck_odds(state, user_id, game, deck_id, &request).await?,
                &sections,
            ))
        }
        AnalysisKind::Legality => AnalysisResult::Legality(
            owned_deck_legality(state, user_id, game, deck_id)
                .await?
                .map(project::legality),
        ),
        AnalysisKind::Mana => AnalysisResult::Mana(project::mana(
            owned_deck_mana(state, user_id, game, deck_id).await?,
        )),
        AnalysisKind::Roles => AnalysisResult::Roles(project::roles(
            owned_deck_roles(state, user_id, game, deck_id).await?,
        )),
        AnalysisKind::Bracket => AnalysisResult::Bracket(
            owned_deck_bracket(state, user_id, game, deck_id)
                .await?
                .map(project::bracket),
        ),
        AnalysisKind::Tokens => AnalysisResult::Tokens(cards::tokens(
            owned_deck_tokens(state, user_id, game, deck_id).await?,
        )),
        AnalysisKind::Combos => AnalysisResult::Combos(cards::combos(
            owned_deck_combos(state, user_id, game, deck_id).await?,
        )),
        AnalysisKind::Pricing => {
            let pricing = owned_deck_pricing(state, user_id, game, deck_id).await?;
            let sections = cards::section_names(state, deck_id).await?;
            AnalysisResult::Pricing(cards::pricing(pricing, &sections, inputs.page))
        }
        AnalysisKind::Suggestions => {
            let body = owned_deck_suggestions_body(state, user_id, game, deck_id).await?;
            AnalysisResult::Suggestions(suggestions::project(&body)?)
        }
        AnalysisKind::Goldfish => {
            let sections = own_sections(ctx, game, deck_id).await?;
            let params = goldfish_params(inputs, sections.resolve(&inputs.sections)?);
            AnalysisResult::Goldfish(cards::goldfish(
                owned_deck_goldfish(state, user_id, game, deck_id, &params).await?,
                &sections,
            ))
        }
    })
}

/// A published precon, through the `precon_*_for` cores. `kind` is one [`Source::supports`]
/// passed for a precon.
pub(super) async fn precon(
    ctx: &ToolContext<'_>,
    game: &str,
    slug: &str,
    kind: AnalysisKind,
    inputs: &KindInputs,
) -> Result<AnalysisResult, ToolFailure> {
    let state = ctx.state;
    Ok(match kind {
        AnalysisKind::Stats => {
            let sections = AnalysisSections::of_precon();
            let params = stats_params(inputs, sections.resolve(&inputs.sections)?);
            AnalysisResult::Stats(project::stats(
                precon_stats_for(state, game, slug, &params).await?,
                inputs.card.as_deref(),
                &sections,
            ))
        }
        AnalysisKind::Odds => {
            let sections = AnalysisSections::of_precon();
            let request = odds_request(inputs, sections.resolve(&inputs.sections)?);
            AnalysisResult::Odds(project::odds(
                precon_odds_for(state, game, slug, &request).await?,
                &sections,
            ))
        }
        AnalysisKind::Legality => AnalysisResult::Legality(
            precon_legality_for(state, game, slug)
                .await?
                .map(project::legality),
        ),
        AnalysisKind::Mana => {
            AnalysisResult::Mana(project::mana(precon_mana_for(state, game, slug).await?))
        }
        AnalysisKind::Roles => {
            AnalysisResult::Roles(project::roles(precon_roles_for(state, game, slug).await?))
        }
        AnalysisKind::Bracket => AnalysisResult::Bracket(
            precon_bracket_for(state, game, slug)
                .await?
                .map(project::bracket),
        ),
        AnalysisKind::Tokens => {
            AnalysisResult::Tokens(cards::tokens(precon_tokens_for(state, game, slug).await?))
        }
        AnalysisKind::Combos => {
            AnalysisResult::Combos(cards::combos(precon_combos_for(state, game, slug).await?))
        }
        AnalysisKind::Goldfish => {
            let sections = AnalysisSections::of_precon();
            let params = goldfish_params(inputs, sections.resolve(&inputs.sections)?);
            AnalysisResult::Goldfish(cards::goldfish(
                precon_goldfish_for(state, game, slug, &params).await?,
                &sections,
            ))
        }
        // Refused by `check_kind` before the charge; kept a failure, never a panic.
        AnalysisKind::Pricing | AnalysisKind::Suggestions => {
            return Err(Source::Precon(slug).unsupported(kind));
        }
    })
}

/// Another user's public deck: resolved through the public share's own gate, then the
/// `public_deck_*_for` cores. `kind` is one [`Source::supports`] passed for a public deck.
pub(super) async fn public(
    ctx: &ToolContext<'_>,
    game: &str,
    handle: &str,
    deck_id: i32,
    kind: AnalysisKind,
    inputs: &KindInputs,
) -> Result<AnalysisResult, ToolFailure> {
    let state = ctx.state;
    // Another game's public deck is the same not-found as a private one: every deck tool is
    // scoped to its `game`.
    let (_owner, deck) = public_deck(ctx, handle, deck_id, game).await?;
    Ok(match kind {
        AnalysisKind::Stats => {
            let sections = AnalysisSections::of_deck(state, deck.id).await?;
            let params = stats_params(inputs, sections.resolve(&inputs.sections)?);
            AnalysisResult::Stats(project::stats(
                public_deck_stats_for(state, &deck, &params).await?,
                inputs.card.as_deref(),
                &sections,
            ))
        }
        AnalysisKind::Odds => {
            let sections = AnalysisSections::of_deck(state, deck.id).await?;
            let request = odds_request(inputs, sections.resolve(&inputs.sections)?);
            AnalysisResult::Odds(project::odds(
                public_deck_odds_for(state, &deck, &request).await?,
                &sections,
            ))
        }
        AnalysisKind::Legality => AnalysisResult::Legality(
            public_deck_legality_for(state, &deck)
                .await?
                .map(project::legality),
        ),
        AnalysisKind::Mana => {
            AnalysisResult::Mana(project::mana(public_deck_mana_for(state, &deck).await?))
        }
        AnalysisKind::Roles => {
            AnalysisResult::Roles(project::roles(public_deck_roles_for(state, &deck).await?))
        }
        AnalysisKind::Bracket => AnalysisResult::Bracket(
            public_deck_bracket_for(state, &deck)
                .await?
                .map(project::bracket),
        ),
        AnalysisKind::Tokens => {
            AnalysisResult::Tokens(cards::tokens(public_deck_tokens_for(state, &deck).await?))
        }
        AnalysisKind::Combos => {
            AnalysisResult::Combos(cards::combos(public_deck_combos_for(state, &deck).await?))
        }
        AnalysisKind::Pricing => {
            let pricing = public_deck_pricing_for(state, &deck).await?;
            let sections = cards::section_names(state, deck.id).await?;
            AnalysisResult::Pricing(cards::pricing(pricing, &sections, inputs.page))
        }
        AnalysisKind::Goldfish => {
            let sections = AnalysisSections::of_deck(state, deck.id).await?;
            let params = goldfish_params(inputs, sections.resolve(&inputs.sections)?);
            AnalysisResult::Goldfish(cards::goldfish(
                public_deck_goldfish_for(state, &deck, &params).await?,
                &sections,
            ))
        }
        // Refused by `check_kind` before the charge; kept a failure, never a panic.
        AnalysisKind::Suggestions => {
            return Err(Source::Public { handle, deck_id }.unsupported(kind));
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(
        deck_id: Option<i64>,
        handle: Option<&str>,
        precon: Option<&str>,
    ) -> GetDeckAnalysisInput {
        GetDeckAnalysisInput {
            deck_id,
            handle: handle.map(str::to_string),
            precon: precon.map(str::to_string),
            kind: AnalysisKind::Stats,
            card: None,
            cards_seen: None,
            seed: None,
            mulligans: None,
            bottom: None,
            draws: None,
            opening: None,
            sections: None,
            conditions: None,
            page: None,
            game: None,
        }
    }

    #[test]
    fn every_library_and_hand_input_reaches_the_core() {
        let inputs = KindInputs {
            card: Some("Bolt".into()),
            cards_seen: Some(9),
            seed: Some(5),
            mulligans: Some(2),
            bottom: vec!["a".into(), "b".into()],
            draws: Some(4),
            opening: Some(8),
            ..KindInputs::default()
        };
        let hand = goldfish_params(&inputs, Some("3,4".into()));
        assert_eq!((hand.seed, hand.mulligans), (Some(5), Some(2)));
        assert_eq!(hand.bottom.as_deref(), Some("a,b"));
        assert_eq!((hand.draws, hand.opening), (Some(4), Some(8)));
        assert_eq!(hand.sections.as_deref(), Some("3,4"));
        let stats = stats_params(&inputs, Some("3".into()));
        assert_eq!(stats.sections.as_deref(), Some("3"));
        assert_eq!(stats.card.as_deref(), Some("Bolt"));
        assert_eq!(stats.cards_seen, Some(9));

        // Nothing named = the core's defaults (no bottom, the default library).
        let defaults = goldfish_params(&KindInputs::default(), None);
        assert!(defaults.bottom.is_none() && defaults.sections.is_none());
        assert!(defaults.draws.is_none() && defaults.opening.is_none());
    }

    #[test]
    fn exactly_one_source() {
        assert_eq!(source(&input(Some(3), None, None)).unwrap(), Source::Own(3));
        assert_eq!(
            source(&input(Some(3), Some(" alice-0001 "), None)).unwrap(),
            Source::Public {
                handle: "alice-0001",
                deck_id: 3
            }
        );
        assert_eq!(
            source(&input(None, None, Some(" turtle-power "))).unwrap(),
            Source::Precon("turtle-power")
        );
        // Blank strings count as absent.
        assert_eq!(
            source(&input(Some(3), Some("  "), Some(""))).unwrap(),
            Source::Own(3)
        );
        for bad in [
            input(None, None, None),
            input(Some(3), None, Some("slug")),
            input(Some(3), Some("alice-0001"), Some("slug")),
            input(None, Some("alice-0001"), Some("slug")),
        ] {
            assert_eq!(source(&bad).unwrap_err().0, ONE_SOURCE, "{bad:?}");
        }
        let lone_handle = source(&input(None, Some("alice-0001"), None)).unwrap_err();
        assert!(lone_handle.0.contains("deck_id"), "{}", lone_handle.0);
        // Ranges and lengths, per source.
        assert!(source(&input(Some(0), None, None)).is_err());
        assert!(source(&input(Some(0), Some("alice-0001"), None)).is_err());
        let long_handle = "x".repeat(crate::mcp::tools::public_handle::MAX_HANDLE_CHARS + 1);
        assert!(
            source(&input(Some(1), Some(&long_handle), None))
                .unwrap_err()
                .0
                .contains("handle")
        );
        let long_slug = "x".repeat(MAX_SLUG_CHARS + 1);
        assert!(
            source(&input(None, None, Some(&long_slug)))
                .unwrap_err()
                .0
                .contains("precon")
        );
    }

    #[test]
    fn each_source_has_its_rest_surfaces_kinds() {
        let own = Source::Own(1);
        let precon = Source::Precon("x");
        let public = Source::Public {
            handle: "alice-0001",
            deck_id: 1,
        };
        for kind in ALL_KINDS {
            assert!(own.supports(kind), "{kind:?}");
            assert!(own.check_kind(kind).is_ok());
        }
        let names = |source: Source<'_>| -> Vec<&str> {
            ALL_KINDS
                .iter()
                .filter(|k| source.supports(**k))
                .map(|k| k.as_str())
                .collect()
        };
        // The precon routes: stats, odds, legality, bracket, tokens, mana, combos, roles,
        // goldfish.
        assert_eq!(
            names(precon),
            [
                "stats", "odds", "legality", "mana", "roles", "bracket", "tokens", "combos",
                "goldfish"
            ]
        );
        // The public routes: those plus pricing.
        assert_eq!(
            names(public),
            [
                "stats", "odds", "legality", "mana", "roles", "bracket", "tokens", "combos",
                "pricing", "goldfish"
            ]
        );

        let message = public.check_kind(AnalysisKind::Suggestions).unwrap_err().0;
        assert!(
            message.contains("only for the user's own decks"),
            "{message}"
        );
        assert!(message.contains("user's own collection"), "{message}");
        assert!(message.contains("pricing, goldfish"), "{message}");
        let message = precon.check_kind(AnalysisKind::Pricing).unwrap_err().0;
        assert!(
            message.contains("\"pricing\" is not available for a precon"),
            "{message}"
        );
        assert!(
            message.contains("for a precon use one of: stats, odds, legality"),
            "{message}"
        );
        assert!(!message.contains("pricing,"), "{message}");
    }
}
