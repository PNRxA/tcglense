//! **Tools** — the play-aid surfaces that sit beside the catalog rather than inside it.
//!
//! A tool is not a catalog read and not a holdings surface: it's something you *use* while
//! playing or building, backed by its own per-user rows. The SPA groups them under
//! `/tools` the way the rules-keyword glossary is grouped under `/keywords`, and the API
//! mirrors that with a `/api/tools/{game}/...` namespace so a second tool adds a module
//! here instead of a new top-level route family.
//!
//! There are three. [`life`] is the life counter — a tracked game of MTG with its seats, their
//! life totals, the full gain/loss history, and (through the optional per-seat deck link) a
//! win/loss record per deck. [`play`] is the online manual table: a room of seats playing a
//! real game over a WebSocket, which is the first surface in the app that is neither a public
//! catalog read nor a per-user one — a guest with no account can hold a seat. [`draft`] is a
//! booster draft against server-side bots (session-only), whose finished seats' decks are a
//! deck source at the [`play`] table — how the user plays their draft against the AI
//! assistant seat, which can sit down with a bot's deck. [`leagues`] sits on top of the life
//! counter: a roster, pairings and standings whose results are read from the life-counter
//! games its matches are linked to.

pub mod draft;
pub mod leagues;
pub mod life;
pub mod play;
