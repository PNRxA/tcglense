//! The **draft engine**: a booster draft around a table of server-side bot drafters, as pure
//! code — no database, no clock, no randomness the caller didn't seed. The HTTP surface
//! (`handlers::tools::draft`) loads a session row, hands this module the decoded state and
//! the card facts it needs, and writes back what comes out.
//!
//! **The table.** Seat 0 is the user; seats 1.. are bots. Every seat starts each round with
//! one sealed pack (dealt by the pack opener, `handlers::catalog::boosters`). One *step* is
//! everyone holding a non-empty pack taking one card from it — the user the card they chose,
//! each bot the card [`bot::choose`] scores highest — and then every pack moving one seat:
//! to the **left** (seat `i` → `i + 1`) in odd rounds, to the **right** in even rounds, as at
//! a paper table. When every pack is empty the next round's packs are opened; after the last
//! round the draft is complete. A seat whose pack is empty simply doesn't pick that step, so
//! packs of unequal size (a booster variant with a foil, a pack whose card row vanished) need
//! no special case — and when the user's own pack is empty while others still hold cards, the
//! bots keep picking and passing ([`Table::settle`]) until a card reaches the user.
//!
//! **Determinism.** Everything here is a function of the session seed and the user's picks:
//! a bot's ties are broken by the shared SplitMix64 stream ([`crate::handlers::shared::rng`])
//! derived from `(seed, step, seat)`, never by anything the client sends. Replaying the same
//! picks against the same packs replays the same draft.
//!
//! **Hidden information** is the handler's to enforce (a bot's picks and every other seat's
//! pack never reach the wire before the draft is complete); this module just holds it all.
//!
//! [`build::auto_build`] turns a finished seat's picks into a 40-card limited deck: the best
//! two colours, ~23 playables and 17 basics split by the deck's coloured pips. It runs once,
//! as the draft completes, and the result is frozen in the stored table
//! ([`engine::FrozenBuild`]) — every later read is [`Table::seat_build`], never a rebuild
//! from facts the catalog sync has since changed.

pub mod bot;
pub mod build;
pub mod engine;
pub mod facts;

pub use build::AutoBuild;
pub use engine::{DraftCard, PickError, Table, TableState};
pub use facts::{CardFacts, CardFactsRow, FactsMap, color_letters};
