//! The binder import's wire shapes: what to import (a set or a sealed product), how to order
//! and lay it out, the dry run's body, and the plan both answer with.

use serde::{Deserialize, Serialize};

use super::super::BinderDetail;

/// What to import: every printing of a **set** (its grid rows — a folded foil-★ is not a
/// printing of its own), or a sealed **product**'s guaranteed contents.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BinderImportSource {
    Set(BinderImportSetSource),
    Product(BinderImportProductSource),
}

/// A set, by code (any case).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(deny_unknown_fields)]
pub struct BinderImportSetSource {
    pub code: String,
}

/// A sealed product, by the id the products API exposes (`/api/games/{game}/products/{id}`).
/// Only a product with a fixed card list (a deck, a Secret Lair drop) can be imported.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(deny_unknown_fields)]
pub struct BinderImportProductSource {
    pub id: String,
}

/// The order entries take: `number` (set, then collector number), `name` (case-insensitive,
/// ties in collector order) or `type` (the card's primary type, then name).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum BinderImportOrder {
    #[default]
    Number,
    Name,
    Type,
}

/// Which entries get a copy: `owned` — only those the collection has a free copy of (linked
/// binders only); `all` — every entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum BinderImportFill {
    Owned,
    All,
}

/// Where the import starts in a binder that isn't empty: the first slot of the page after
/// the last filled or reserved page slot (`next_page`), or the slot right after it
/// (`next_slot`). An import never reads or fills the cover pockets.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum BinderImportStart {
    #[default]
    NextPage,
    NextSlot,
}

/// What to import and how — the dry run's `import`. `fill` defaults to `owned` for a linked
/// binder and `all` for a standalone one (which can only take `all`); `leave_gaps` reserves a
/// slot for every entry not placed, in order.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(deny_unknown_fields)]
pub struct BinderImportSpec {
    pub source: BinderImportSource,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub order: Option<BinderImportOrder>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub fill: Option<BinderImportFill>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub leave_gaps: Option<bool>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub start: Option<BinderImportStart>,
}

/// Body of `POST /api/binders/{game}/{binder_id}/import` (and `CreateBinderRequest.import`):
/// the [`BinderImportSpec`] plus `add_to_collection` — `fill: "all"` on a linked binder adds
/// the copies the collection can't cover instead of refusing with `not_in_collection`.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(deny_unknown_fields)]
pub struct ImportBinderRequest {
    pub source: BinderImportSource,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub order: Option<BinderImportOrder>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub fill: Option<BinderImportFill>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub leave_gaps: Option<bool>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub start: Option<BinderImportStart>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub add_to_collection: Option<bool>,
}

impl ImportBinderRequest {
    /// The spec half (everything but `add_to_collection`).
    pub(crate) fn spec(&self) -> BinderImportSpec {
        BinderImportSpec {
            source: self.source.clone(),
            order: self.order,
            fill: self.fill,
            leave_gaps: self.leave_gaps,
            start: self.start,
        }
    }
}

/// Body of `POST /api/binders/{game}/import/preview`: the import to plan, against exactly one
/// of an existing binder (`binder_id`) or a new empty one (`linked`, with its page shape —
/// `rows`/`cols` default 3 and apply only with `linked`).
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
#[serde(deny_unknown_fields)]
pub struct PreviewBinderImportRequest {
    pub import: BinderImportSpec,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub binder_id: Option<i32>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub linked: Option<bool>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub rows: Option<i32>,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub cols: Option<i32>,
}

/// What an import does (or, from the dry run, would do). The real import refuses exactly when
/// this says so: `placed + reserved == 0` (nothing to import), `!fits`, or `uncovered > 0`
/// without `add_to_collection` (`not_in_collection`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct BinderImportPlan {
    /// The set's or product's name.
    pub source_name: String,
    /// Entries in the source: one per set printing, or one per card the product guarantees.
    pub total: i64,
    /// Entries that get a copy (a slot filled).
    pub placed: i64,
    /// Entries that get a reserved, empty slot (`leave_gaps` only).
    pub reserved: i64,
    /// Placed copies the collection can't cover — what `add_to_collection` would add (linked
    /// binder, `fill: "all"`); `0` otherwise.
    pub uncovered: i64,
    /// The first page slot the import uses (never negative — an import never fills the cover).
    pub start_position: i32,
    /// Slots the import needs from `start_position` on.
    pub slots_needed: i64,
    /// Slots left from `start_position` to the binder's last slot.
    pub slots_available: i64,
    /// Whether `slots_needed ≤ slots_available` — an import that doesn't fit is refused
    /// whole, never truncated.
    pub fits: bool,
}

/// The result of an import: the plan it carried out, the copies it added to the collection
/// (`0` unless `add_to_collection` was set and needed) and the binder as it now stands.
#[derive(Debug, Serialize, utoipa::ToSchema)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ImportBinderResponse {
    pub plan: BinderImportPlan,
    pub added_to_collection: i64,
    pub binder: BinderDetail,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_source_is_tagged_by_kind_and_refuses_unknown_fields() {
        let set: BinderImportSource =
            serde_json::from_str(r#"{ "kind": "set", "code": "dmu" }"#).expect("set");
        assert_eq!(
            set,
            BinderImportSource::Set(BinderImportSetSource { code: "dmu".into() })
        );
        let product: BinderImportSource =
            serde_json::from_str(r#"{ "kind": "product", "id": "900004" }"#).expect("product");
        assert_eq!(
            product,
            BinderImportSource::Product(BinderImportProductSource {
                id: "900004".into()
            })
        );
        for bad in [
            r#"{ "kind": "set", "code": "dmu", "extra": 1 }"#,
            r#"{ "kind": "set", "id": "dmu" }"#,
            r#"{ "kind": "deck", "id": "1" }"#,
            r#"{ "code": "dmu" }"#,
        ] {
            assert!(
                serde_json::from_str::<BinderImportSource>(bad).is_err(),
                "{bad}"
            );
        }
    }
}
