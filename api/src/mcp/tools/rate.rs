//! The stricter per-user rate classes a tool charges itself. `/api/mcp` is one path in the
//! General bucket, so a tool doing an Analytics or Import class's work charges that class
//! through [`charge_user_class`] — the very bucket the REST routes drain, so an assistant and
//! the TCGLense app share one budget. One [`Budget`] per kind of work names it once: the
//! description's sentence and the refusal both read the per-minute figure off the class's
//! own quota ([`StricterClass::per_minute`]).

use std::time::Duration;

use crate::ratelimit::{StricterClass, charge_user_class};

use super::{ToolContext, ToolFailure};

/// A kind of work a tool charges to a stricter class, and how its refusal names it.
pub struct Budget {
    pub class: StricterClass,
    /// What is limited, as the start of a sentence ("deck analysis").
    pub work: &'static str,
    /// What else spends the same budget in the app.
    pub shared_with: &'static str,
    /// What a refused call did not do ("nothing was computed").
    pub untouched: &'static str,
}

/// `get_deck_analysis`: the REST analysis reads' Analytics class.
pub const ANALYSIS: Budget = Budget {
    class: StricterClass::Analytics,
    work: "deck analysis",
    shared_with: "the deck analysis in the TCGLense app",
    untouched: "nothing was computed",
};

/// `add_deck_to_collection`: the REST add-to-collection and import routes' Import class.
pub const COLLECTION_ADD: Budget = Budget {
    class: StricterClass::Import,
    work: "adding a deck to the collection",
    shared_with: "imports in the TCGLense app",
    untouched: "nothing was added",
};

/// `get_holdings_analysis`' breakdown and collection-analytics kinds: the REST
/// `…/breakdown`, `value-history`, `value-change` and `movers` reads' Analytics class.
pub const HOLDINGS_ANALYSIS: Budget = Budget {
    class: StricterClass::Analytics,
    work: "collection and wish-list analytics",
    shared_with: "the collection and wish-list analytics in the TCGLense app",
    untouched: "nothing was computed",
};

/// `get_buy_list`: the REST shopping lists' (`wishlist/{game}/buy-list`,
/// `decks/{game}/needed/buy-list`, a precon's and a binder's gaps' buy lists) Analytics class.
pub const BUY_LIST: Budget = Budget {
    class: StricterClass::Analytics,
    work: "building a buy list",
    shared_with: "the analytics and buy lists in the TCGLense app",
    untouched: "nothing was read",
};

/// `get_shared_cards`: the REST contention read's (`decks/{game}/shared-cards`) Analytics
/// class.
pub const SHARED_CARDS: Budget = Budget {
    class: StricterClass::Analytics,
    work: "comparing decks for shared cards",
    shared_with: "the analytics and buy lists in the TCGLense app",
    untouched: "nothing was read",
};

/// `get_buildable_precons` and `get_needed_cards` with a `precon`: the REST "what can I build"
/// reads' (`collection/{game}/buildable/…`) Analytics class.
pub const BUILDABLE: Budget = Budget {
    class: StricterClass::Analytics,
    work: "comparing the collection with precons",
    shared_with: "the collection analytics and buy lists in the TCGLense app",
    untouched: "nothing was read",
};

/// `import_collection`: the REST collection import routes' (link, upload, paste) Import class.
pub const COLLECTION_IMPORT: Budget = Budget {
    class: StricterClass::Import,
    work: "importing into the collection",
    shared_with: "imports in the TCGLense app",
    untouched: "nothing was imported",
};

/// `import_deck`: the REST deck import route's Import class.
pub const DECK_IMPORT: Budget = Budget {
    class: StricterClass::Import,
    work: "importing a deck",
    shared_with: "imports in the TCGLense app",
    untouched: "no deck was created",
};

/// `create_deck` with `from_opening`: the REST `decks/{game}/from-opening` route's Import
/// class (a seeded opening of up to 1,200 cards written in one transaction).
pub const OPENING_DECK: Budget = Budget {
    class: StricterClass::Import,
    work: "saving a simulated opening as a deck",
    shared_with: "imports in the TCGLense app",
    untouched: "no deck was created",
};

/// `export_holdings`: the REST collection CSV and card-list exports' Analytics class (the
/// wish-list card export's too).
pub const HOLDINGS_EXPORT: Budget = Budget {
    class: StricterClass::Analytics,
    work: "exporting the collection or wish list",
    shared_with: "the collection analytics and exports in the TCGLense app",
    untouched: "nothing was exported",
};

/// `fill_binder_gaps`: the REST fill route's (`binders/{game}/{id}/reservations/fill`) Import
/// class.
pub const BINDER_FILL: Budget = Budget {
    class: StricterClass::Import,
    work: "filling binder gaps",
    shared_with: "imports in the TCGLense app",
    untouched: "nothing was placed",
};

/// `add_binder_gaps_to_wish_list`: the REST route's (`binders/{game}/{id}/reservations/wishlist`)
/// Import class.
pub const BINDER_WISHLIST: Budget = Budget {
    class: StricterClass::Import,
    work: "adding binder gaps to the wish list",
    shared_with: "imports in the TCGLense app",
    untouched: "nothing was added",
};

/// `print_card` and `print_slip`: the REST card and slip print routes'
/// (`printers/{id}/{print,slips}`) Import class — a server-side render that queues paper.
pub const PRINT: Budget = Budget {
    class: StricterClass::Import,
    work: "printing cards and slips",
    shared_with: "printing and imports in the TCGLense app",
    untouched: "nothing was printed",
};

impl Budget {
    /// The sentence a tool's description states the budget with.
    pub fn sentence(&self) -> String {
        format!(
            "Rate limited: {} calls a minute, shared with {}.",
            self.class.per_minute(),
            self.shared_with
        )
    }

    /// The failure a call over the budget gets: what is limited, the budget and who shares
    /// it, that nothing was done, and the whole seconds to wait. `retry_after` is the
    /// limiter's `Retry-After` figure — the raw wait **floored** (min 1, kept byte-identical
    /// for REST) — so the message names one second more: a model that waits exactly what it
    /// is told is then never refused again for having waited a fraction too little.
    pub fn refusal(&self, tool: &str, retry_after: Duration) -> ToolFailure {
        let seconds = retry_after.as_secs() + 1;
        let unit = if seconds == 1 { "second" } else { "seconds" };
        ToolFailure::new(format!(
            "rate limited: {} is limited to {} calls a minute, shared with {}, so {}; wait \
             {seconds} {unit} before calling {tool} again (other tools are unaffected)",
            self.work,
            self.class.per_minute(),
            self.shared_with,
            self.untouched,
        ))
    }

    /// Charge one unit of the budget for the calling user — before the tool reads or writes
    /// anything, so a refused call does neither.
    pub async fn charge(&self, ctx: &ToolContext<'_>, tool: &str) -> Result<(), ToolFailure> {
        charge_user_class(ctx.state, self.class, ctx.principal.user.id)
            .await
            .map_err(|wait| self.refusal(tool, wait))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_names_the_budget_and_a_wait_rounded_past_the_floor() {
        // The limiter reports a 5.9 s wait as `Retry-After: 5`; waiting 5 would be refused
        // again, so the refusal names 6.
        let message = ANALYSIS
            .refusal("get_deck_analysis", Duration::from_secs(5))
            .0;
        for phrase in [
            "rate limited: deck analysis",
            "30 calls a minute",
            "TCGLense app",
            "nothing was computed",
            "wait 6 seconds before calling get_deck_analysis",
        ] {
            assert!(message.contains(phrase), "{phrase}: {message}");
        }
        let message = COLLECTION_ADD
            .refusal("add_deck_to_collection", Duration::ZERO)
            .0;
        assert!(message.contains("10 calls a minute"), "{message}");
        assert!(message.contains("nothing was added"), "{message}");
        assert!(message.contains("wait 1 second "), "{message}");
        assert!(!message.ends_with('.'), "{message}");
    }

    #[test]
    fn the_description_sentence_reads_the_quota() {
        assert_eq!(
            ANALYSIS.sentence(),
            "Rate limited: 30 calls a minute, shared with the deck analysis in the TCGLense app."
        );
        assert!(COLLECTION_ADD.sentence().contains("10 calls a minute"));
    }
}
