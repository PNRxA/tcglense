//! The **preview** (dry-run) seam of the MCP write tools (issue #774).
//!
//! A write tool whose outcome isn't obvious from its arguments — a saturating remove, a
//! section delete, a replace-mode import — takes an optional `preview: true`. The answer is
//! the real result's shape plus `preview: true`, and **nothing is written**.
//!
//! The mechanism is the real core, rolled back — never a second copy of its arithmetic:
//!
//! * the tool opens one transaction ([`begin`]) and hands it to the cores' `_in` forms in
//!   place of the pool. A core that opens its own transaction opens a **savepoint** under it
//!   (`TransactionTrait::begin` on a transaction), so each item keeps the atomicity it has in
//!   a real call — a refused item rolls back alone — while a later item still sees an earlier
//!   item's writes (two items touching one card interact);
//! * the tool builds its answer from what the cores returned, then [`discard`]s the
//!   transaction;
//! * the side effects that sit outside and after a real write's transaction
//!   (`bump_surface_holdings`, `after_product_write`, `bump_holdings`) are skipped.
//!
//! While the preview transaction is open, **every** read and write goes through it — never
//! `state.db`. A read on the pool would miss the transaction's own writes, and on a
//! single-connection pool (the test harness's `sqlite::memory:`) it would wait forever for
//! the connection the transaction holds.
//!
//! The one transaction also means a preview holds **every** item's row locks until it ends,
//! not one item's at a time as a real call does. On Postgres a multi-item preview racing the
//! same user's conflicting real write can therefore be picked as a deadlock victim and fail —
//! nothing is written either way, the same trade-off a multi-row import already makes.
//!
//! A preview is still a write tool's call: the write-scope check in `server.rs`'s dispatch
//! precedes argument parsing, so a read-only credential is refused, and the tool charges the
//! same rate class as the real call (it does the same work).

use sea_orm::{DatabaseTransaction, TransactionTrait};

use crate::error::AppError;
use crate::state::AppState;

use super::ToolFailure;

/// Whether a call asked for a preview (`preview` absent = a real call).
pub fn requested(flag: Option<bool>) -> bool {
    flag.unwrap_or(false)
}

/// `skip_serializing_if` for an output's `preview` flag: a real call's answer carries no
/// `preview` key at all, a preview's carries `preview: true`.
#[allow(clippy::trivially_copy_pass_by_ref)] // serde's `skip_serializing_if` passes `&bool`
pub fn is_false(preview: &bool) -> bool {
    !*preview
}

/// Open the transaction a preview runs in (see the module doc).
pub async fn begin(state: &AppState) -> Result<DatabaseTransaction, ToolFailure> {
    state
        .db
        .begin()
        .await
        .map_err(|e| ToolFailure::from(AppError::from(e)))
}

/// End a preview: roll back everything its transaction wrote.
pub async fn discard(txn: DatabaseTransaction) -> Result<(), ToolFailure> {
    txn.rollback()
        .await
        .map_err(|e| ToolFailure::from(AppError::from(e)))
}

/// [`begin`] when the call is a preview, else `None` — for a tool whose items run on the
/// preview's transaction or, in a real call, on the pool through the core's own wrapper.
pub async fn begin_if(
    state: &AppState,
    preview: bool,
) -> Result<Option<DatabaseTransaction>, ToolFailure> {
    if preview {
        Ok(Some(begin(state).await?))
    } else {
        Ok(None)
    }
}

/// [`discard`] a [`begin_if`] transaction, if one was opened.
pub async fn discard_if(txn: Option<DatabaseTransaction>) -> Result<(), ToolFailure> {
    match txn {
        Some(txn) => discard(txn).await,
        None => Ok(()),
    }
}
