//! The arrange wire shapes: one page-order operation per request, and what it did.

use serde::{Deserialize, Serialize};

use super::super::BinderDetail;

/// Body of `POST /api/binders/{game}/{binder_id}/arrange`: one page-order operation, tagged by
/// `op`. Every position is a **page slot** (`0..1080`) — the cover is not part of the page
/// order. Cards and reserved gaps move together; a gap is never released except by `remove`.
///
/// - `move` — lift the pockets at `positions` (1–1080 distinct page slots, taken in ascending
///   order; an empty one travels as spacing) and re-insert them as one block starting at `to`.
///   Everything else between the block's old and new place keeps its order and closes up;
///   nothing outside that span moves.
/// - `shift` — move every card and gap at `from` or later by `to - from` (leftward only into
///   empty slots).
/// - `remove` — empty the pockets at `positions` (a card deleted, a gap cleared, an empty one
///   fine); with `close_up`, everything after each removed pocket moves back to close it.
/// - `compact` — pack every card and gap at `from` (default `0`) or later together, keeping
///   their order.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum ArrangeBinderRequest {
    Move(ArrangeBinderMove),
    Shift(ArrangeBinderShift),
    Remove(ArrangeBinderRemove),
    Compact(ArrangeBinderCompact),
}

/// `op: "move"` — the pockets at `positions` become one block starting at `to`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(deny_unknown_fields)]
pub struct ArrangeBinderMove {
    pub positions: Vec<i32>,
    pub to: i32,
}

/// `op: "shift"` — every card and gap at `from` or later moves by `to - from`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(deny_unknown_fields)]
pub struct ArrangeBinderShift {
    pub from: i32,
    pub to: i32,
}

/// `op: "remove"` — empty the pockets at `positions`; `close_up` (default `false`) removes the
/// pockets themselves, closing up everything after them.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(deny_unknown_fields)]
pub struct ArrangeBinderRemove {
    pub positions: Vec<i32>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub close_up: Option<bool>,
}

/// `op: "compact"` — pack every card and gap at `from` (default `0`) or later together.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(deny_unknown_fields)]
pub struct ArrangeBinderCompact {
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub from: Option<i32>,
}

/// The result of an arrange: the cards and gaps whose position changed (`moved`), the cards
/// deleted (`removed`) and the gaps cleared (`cleared`) — all `0` when nothing changed — and
/// the binder as it now stands.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ArrangeBinderResponse {
    pub moved: i64,
    pub removed: i64,
    pub cleared: i64,
    pub binder: BinderDetail,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_operation_is_tagged_by_op_and_refuses_unknown_fields() {
        let parse = |json: &str| serde_json::from_str::<ArrangeBinderRequest>(json);
        assert_eq!(
            parse(r#"{ "op": "move", "positions": [3, 1], "to": 9 }"#).ok(),
            Some(ArrangeBinderRequest::Move(ArrangeBinderMove {
                positions: vec![3, 1],
                to: 9
            }))
        );
        assert_eq!(
            parse(r#"{ "op": "shift", "from": 4, "to": 0 }"#).ok(),
            Some(ArrangeBinderRequest::Shift(ArrangeBinderShift {
                from: 4,
                to: 0
            }))
        );
        assert_eq!(
            parse(r#"{ "op": "remove", "positions": [2] }"#).ok(),
            Some(ArrangeBinderRequest::Remove(ArrangeBinderRemove {
                positions: vec![2],
                close_up: None
            }))
        );
        assert_eq!(
            parse(r#"{ "op": "remove", "positions": [2], "close_up": true }"#).ok(),
            Some(ArrangeBinderRequest::Remove(ArrangeBinderRemove {
                positions: vec![2],
                close_up: Some(true)
            }))
        );
        assert_eq!(
            parse(r#"{ "op": "compact" }"#).ok(),
            Some(ArrangeBinderRequest::Compact(ArrangeBinderCompact {
                from: None
            }))
        );
        assert_eq!(
            parse(r#"{ "op": "compact", "from": 7 }"#).ok(),
            Some(ArrangeBinderRequest::Compact(ArrangeBinderCompact {
                from: Some(7)
            }))
        );
        for bad in [
            r#"{ "op": "move", "positions": [1], "to": 2, "extra": 1 }"#,
            r#"{ "op": "shift", "from": 1 }"#,
            r#"{ "op": "compact", "to": 1 }"#,
            r#"{ "op": "swap", "from": 1, "to": 2 }"#,
            r#"{ "positions": [1], "to": 2 }"#,
            r#"{ "op": "remove", "positions": [1], "close_up": "yes" }"#,
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
}
