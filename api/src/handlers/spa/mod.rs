//! Server-rendered SPA documents: the built `index.html` served per URL with that page's real
//! head tags (title, description, robots, canonical, Open Graph / Twitter, JSON-LD) and a short
//! plain-HTML summary of its content — so a crawler that never runs JavaScript sees the page,
//! not the one empty shell every URL used to share — plus real `404`s for paths the SPA has no
//! route for and catalog URLs that name nothing.
//!
//! One concern per file:
//!
//! * [`routes`] — the SPA route table (pinned to `web/src/router/index.ts` by a test) and the
//!   vue-router-compatible matcher.
//! * [`load`] — a covered route's catalog reads (the REST/MCP cores) → page + summary, or
//!   not-found.
//! * [`pages`] + [`structured`] — the Rust port of `web/src/lib/pageMeta.ts` /
//!   `structuredData.ts`; [`text`] — the JavaScript string semantics they need; [`wire`] —
//!   the DTO views they read. Pinned to the client by the shared golden fixture
//!   ([`golden_tests`]).
//! * [`summary`] — the in-`#app` content summary.
//! * [`escape`] + [`template`] — output encoding and the shell's head/body injection.
//! * [`shell`] — where the shell comes from (`WEB_ROOT` on disk, or `WEB_SHELL_URL`), cached.
//! * [`handler`] — the axum handler: status, caching, fail-open.

mod escape;
mod handler;
mod load;
mod pages;
mod routes;
mod shell;
mod structured;
mod summary;
mod template;
mod text;
mod wire;

#[cfg(test)]
mod golden_tests;

pub use handler::{SpaDocuments, serve_document};
#[cfg(test)]
pub(crate) use handler::{DOCUMENT_CACHE, DOCUMENT_MARKER};
