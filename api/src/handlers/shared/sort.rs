//! Shared card-list sorting: the user-facing `sort`/`dir` vocabulary and the query
//! ordering it maps to. Reused by the public catalog card lists and the
//! authenticated collection list so both order cards identically.

use sea_orm::{
    Order, QueryOrder,
    sea_query::{Expr, NullOrdering, SimpleExpr},
};

use crate::db::Dialect;
use crate::entities::card;
use crate::error::AppError;
use crate::scryfall::search::{Direction, RARITIES, SortKey};

/// A user-facing card-list sort key. Maps to one or more `card` columns; fields
/// that aren't lexically ordered (rarity, price) sort on a derived expression so
/// the order is meaningful rather than alphabetical/string-wise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SortField {
    /// Collector number (numeric run first, then the raw string) — a set
    /// listing's natural order.
    Number,
    Name,
    Rarity,
    Released,
    /// Mana value (converted mana cost).
    Cmc,
    /// USD market price.
    Price,
    /// Set code (then collector number).
    Set,
    /// Colour-count rank (colourless, mono, multi).
    Color,
    /// A binder's colour order (`wubrg`): white, blue, black, red, green, then
    /// multicoloured, then colourless, lands last — each band by name, then set and
    /// collector number. Distinct from [`SortField::Color`]'s colour-count rank, which
    /// the catalog lists keep.
    Wubrg,
    Power,
    Toughness,
    /// EDHREC popularity rank (ascending = most popular).
    Edhrec,
    /// EUR market price.
    Eur,
    /// MTGO ticket price.
    Tix,
    Artist,
}

impl SortField {
    pub(crate) fn parse(value: &str) -> Result<Self, AppError> {
        Ok(match value {
            "number" | "collector" => SortField::Number,
            "name" => SortField::Name,
            "rarity" => SortField::Rarity,
            "released" | "date" => SortField::Released,
            "cmc" | "mv" => SortField::Cmc,
            "price" | "usd" => SortField::Price,
            "set" => SortField::Set,
            "color" | "colors" => SortField::Color,
            "wubrg" => SortField::Wubrg,
            "power" | "pow" => SortField::Power,
            "toughness" | "tou" => SortField::Toughness,
            "edhrec" => SortField::Edhrec,
            "eur" => SortField::Eur,
            "tix" => SortField::Tix,
            "artist" => SortField::Artist,
            other => return Err(AppError::Validation(format!("unknown sort '{other}'"))),
        })
    }

    /// The direction to use when a caller names a field but no `dir`. Newest,
    /// priciest and rarest first read more usefully than the lexical-ascending
    /// default for those fields.
    pub(crate) fn default_dir(self) -> SortDir {
        match self {
            SortField::Number
            | SortField::Name
            | SortField::Cmc
            | SortField::Set
            | SortField::Color
            | SortField::Wubrg
            | SortField::Power
            | SortField::Toughness
            | SortField::Artist
            // Ascending EDHREC rank = most popular first.
            | SortField::Edhrec => SortDir::Asc,
            SortField::Rarity
            | SortField::Released
            | SortField::Price
            | SortField::Eur
            | SortField::Tix => SortDir::Desc,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SortDir {
    Asc,
    Desc,
}

impl SortDir {
    pub(crate) fn parse(value: &str) -> Result<Self, AppError> {
        match value {
            "asc" => Ok(SortDir::Asc),
            "desc" => Ok(SortDir::Desc),
            other => Err(AppError::Validation(format!(
                "unknown sort direction '{other}'"
            ))),
        }
    }

    pub(crate) fn order(self) -> Order {
        match self {
            SortDir::Asc => Order::Asc,
            SortDir::Desc => Order::Desc,
        }
    }
}

impl From<SortKey> for SortField {
    fn from(key: SortKey) -> Self {
        match key {
            SortKey::Name => SortField::Name,
            SortKey::Set => SortField::Set,
            SortKey::Released => SortField::Released,
            SortKey::Rarity => SortField::Rarity,
            SortKey::Color => SortField::Color,
            SortKey::Cmc => SortField::Cmc,
            SortKey::Power => SortField::Power,
            SortKey::Toughness => SortField::Toughness,
            SortKey::Usd => SortField::Price,
            SortKey::Eur => SortField::Eur,
            SortKey::Tix => SortField::Tix,
            SortKey::Edhrec => SortField::Edhrec,
            SortKey::Artist => SortField::Artist,
            SortKey::Number => SortField::Number,
        }
    }
}

impl From<Direction> for SortDir {
    fn from(dir: Direction) -> Self {
        match dir {
            Direction::Asc => SortDir::Asc,
            Direction::Desc => SortDir::Desc,
        }
    }
}

/// Apply the requested ordering to a card query, ending with a stable `id`
/// tiebreaker so pagination is deterministic across pages even when the chosen
/// field has ties. `group_by_set` keeps each set's cards contiguous (used by the
/// related-sets view in collector-number order); it only makes sense alongside
/// the `Number` field, where a per-set grouping is wanted instead of a single
/// flat run. Rarity and price sort on a derived expression with unknown/missing
/// values pushed last regardless of direction.
/// Generic over the query type so it applies to a plain card `Select` (the catalog
/// lists) or a joined query — e.g. the collection list's `SelectTwo` of holdings +
/// cards — reusing one card-sort implementation for both. Every ordering column is
/// entity-qualified (or a `cards`-only bare column in the derived expressions), so
/// it stays unambiguous under a join.
pub(crate) fn apply_card_sort<Q: QueryOrder>(
    query: Q,
    field: SortField,
    dir: SortDir,
    group_by_set: bool,
    dialect: Dialect,
) -> Q {
    let mut query = if group_by_set {
        query.order_by_asc(card::Column::SetCode)
    } else {
        query
    };
    query = match field {
        SortField::Number => query
            .order_by_with_nulls(
                card::Column::CollectorNumberInt,
                dir.order(),
                NullOrdering::Last,
            )
            .order_by(card::Column::CollectorNumber, dir.order()),
        // Preserve the previous all-cards tiebreak (set, then collector number)
        // so the default listing order is unchanged.
        SortField::Name => query
            .order_by(card::Column::Name, dir.order())
            .order_by_asc(card::Column::SetCode)
            .order_by_with_nulls(
                card::Column::CollectorNumberInt,
                Order::Asc,
                NullOrdering::Last,
            ),
        SortField::Rarity => query
            .order_by_with_nulls(rarity_rank_expr(), dir.order(), NullOrdering::Last)
            .order_by_asc(card::Column::Name),
        SortField::Released => query
            .order_by_with_nulls(card::Column::ReleasedAt, dir.order(), NullOrdering::Last)
            .order_by_asc(card::Column::Name),
        SortField::Cmc => query
            .order_by_with_nulls(card::Column::Cmc, dir.order(), NullOrdering::Last)
            .order_by_asc(card::Column::Name),
        // Fall back to the foil price when there's no regular USD price, so
        // foil-only printings sort by what they actually cost instead of being
        // parked as unpriced (matches the browse tiles' displayed price).
        SortField::Price => query
            .order_by_with_nulls(
                price_real_expr(&["price_usd", "price_usd_foil"], dialect),
                dir.order(),
                NullOrdering::Last,
            )
            .order_by_asc(card::Column::Name),
        SortField::Set => query
            .order_by(card::Column::SetCode, dir.order())
            .order_by_with_nulls(
                card::Column::CollectorNumberInt,
                Order::Asc,
                NullOrdering::Last,
            ),
        SortField::Color => query
            .order_by_with_nulls(color_rank_expr(), dir.order(), NullOrdering::Last)
            .order_by_asc(card::Column::Name),
        // The band never NULL (every row lands in one), so no null ordering is needed;
        // within a band the order is a binder's: name, then printing (set, number).
        SortField::Wubrg => query
            .order_by(wubrg_rank_expr(dialect), dir.order())
            .order_by_asc(card::Column::Name)
            .order_by_asc(card::Column::SetCode)
            .order_by_with_nulls(
                card::Column::CollectorNumberInt,
                Order::Asc,
                NullOrdering::Last,
            )
            .order_by_asc(card::Column::CollectorNumber),
        SortField::Power => query
            .order_by_with_nulls(
                numeric_col_expr("power", dialect),
                dir.order(),
                NullOrdering::Last,
            )
            .order_by_asc(card::Column::Name),
        SortField::Toughness => query
            .order_by_with_nulls(
                numeric_col_expr("toughness", dialect),
                dir.order(),
                NullOrdering::Last,
            )
            .order_by_asc(card::Column::Name),
        SortField::Edhrec => query
            .order_by_with_nulls(card::Column::EdhrecRank, dir.order(), NullOrdering::Last)
            .order_by_asc(card::Column::Name),
        SortField::Eur => query
            .order_by_with_nulls(
                price_real_expr(&["price_eur"], dialect),
                dir.order(),
                NullOrdering::Last,
            )
            .order_by_asc(card::Column::Name),
        SortField::Tix => query
            .order_by_with_nulls(
                price_real_expr(&["price_tix"], dialect),
                dir.order(),
                NullOrdering::Last,
            )
            .order_by_asc(card::Column::Name),
        SortField::Artist => query
            .order_by_with_nulls(card::Column::Artist, dir.order(), NullOrdering::Last)
            .order_by_asc(card::Column::Name),
    };
    query.order_by_asc(card::Column::Id)
}

/// SQL expression mapping `rarity` to its canonical low→high ordinal, reusing the
/// search grammar's rarity ranking (`scryfall::search::RARITIES`) so the sort and
/// the `r>=`/`r<` filters stay in lockstep. Unknown/missing rarities map to NULL
/// so `NULLS LAST` parks them at the end in either direction. The interpolated
/// values are fixed lowercase rarity names and integer ranks — never user input.
fn rarity_rank_expr() -> SimpleExpr {
    let arms: String = RARITIES
        .iter()
        .enumerate()
        .map(|(rank, name)| format!("WHEN '{name}' THEN {rank}"))
        .collect::<Vec<_>>()
        .join(" ");
    Expr::cust(format!("CASE COALESCE(rarity, '') {arms} ELSE NULL END"))
}

/// SQL expression giving a card's sort price: the first non-empty value among
/// `cols` (in order), cast to a real number. Each column is NULL/empty-guarded
/// (so `''` isn't treated as `0`) and the guarded values are `COALESCE`d, so a
/// card priced only in a later column — e.g. a foil-only printing with no regular
/// `price_usd` — still sorts by that price rather than being treated as unpriced.
/// When every column is NULL/empty the result is NULL, so `NULLS LAST` keeps
/// truly-unpriced cards at the end in either direction. `cols` are fixed column
/// names, never user input.
///
/// SQLite's CAST coerces junk to `0.0`, so it keeps its historical inverse
/// null/empty guard (byte-identical output); Postgres's CAST hard-errors on a
/// non-decimal string, so its arm guards the value with the decimal-shape check
/// (`Dialect::decimal_string_guard`) before casting.
fn price_real_expr(cols: &[&str], dialect: Dialect) -> SimpleExpr {
    let arms: Vec<String> = cols
        .iter()
        .map(|col| match dialect {
            Dialect::Sqlite => {
                format!(
                    "CASE WHEN {col} IS NULL OR {col} = '' THEN NULL ELSE CAST({col} AS REAL) END"
                )
            }
            Dialect::Postgres => format!(
                "CASE WHEN {} THEN CAST({col} AS REAL) ELSE NULL END",
                dialect.decimal_string_guard(col)
            ),
        })
        .collect();
    // SQLite's COALESCE needs ≥2 arguments; a single column is emitted bare.
    let expr = match arms.as_slice() {
        [single] => single.clone(),
        _ => format!("COALESCE({})", arms.join(", ")),
    };
    Expr::cust(expr)
}

/// Colour-count rank for `order:color`: colourless (0) first, then mono, then
/// multicoloured. `colors` is a cards-only column, so it's unambiguous under a join.
fn color_rank_expr() -> SimpleExpr {
    Expr::cust(
        "CASE WHEN colors IS NULL OR colors = '' THEN 0 \
         ELSE LENGTH(colors) - LENGTH(REPLACE(colors, ',', '')) + 1 END",
    )
}

/// The binder colour band for `sort=wubrg`: W 0, U 1, B 2, R 3, G 4, multicoloured 5,
/// colourless 6, colourless lands 7. A card's colours are its `colors`; a multi-faced
/// printing carries them per face, so an empty top-level `colors` there falls back to its
/// colour identity (a transforming Delver files under blue, not colourless) — a single-faced
/// colourless card keeps its empty `colors` (an Eldrazi with devoid, a Signet with coloured
/// costs) whatever its identity. Multi-faced is a ` // ` in the type line **or** the name:
/// a Scryfall `reversible_card` printing is stored with `type_line` and `colors` both NULL
/// (`scryfall::map`), so only its `X // X` name says it has faces. Such a printing with an
/// empty identity as well has nothing to band by and stays colourless (6). The land test
/// reads the **front** face only (the type line up to its first ` // `), so an
/// `Artifact // Land` (Treasure Map) is colourless, not a land, while a `Land // …` front
/// face is. `colors` is `scryfall::map`'s comma-joined WUBRG list, so a mono card is exactly
/// one letter. The name is qualified (`"cards"."name"`) so it stays unambiguous under the
/// holdings and set joins; every other column is cards-only. The expression is per-row
/// arithmetic, never a subquery; the substring tests are `Dialect::strpos`, which is
/// case-sensitive on both backends (`LIKE` is not on SQLite), so both band a card alike.
fn wubrg_rank_expr(dialect: Dialect) -> SimpleExpr {
    let type_line = "COALESCE(type_line, '')";
    let name = "COALESCE(\"cards\".\"name\", '')";
    let split = dialect.strpos(type_line, "' // '");
    let multi_faced = format!("({split} > 0 OR {} > 0)", dialect.strpos(name, "' // '"));
    let front = format!(
        "CASE WHEN {split} > 0 THEN SUBSTR({type_line}, 1, {split} - 1) ELSE {type_line} END"
    );
    let land = dialect.strpos(&front, "'Land'");
    let shown = format!(
        "CASE WHEN colors IS NOT NULL AND colors <> '' THEN colors \
         WHEN {multi_faced} THEN color_identity ELSE NULL END"
    );
    Expr::cust(format!(
        "CASE COALESCE({shown}, '') \
         WHEN 'W' THEN 0 WHEN 'U' THEN 1 WHEN 'B' THEN 2 WHEN 'R' THEN 3 WHEN 'G' THEN 4 \
         WHEN '' THEN CASE WHEN {land} > 0 THEN 7 ELSE 6 END \
         ELSE 5 END"
    ))
}

/// Numeric value of a power/toughness-style text column for sorting, or NULL when
/// non-numeric (so `NULLS LAST` parks `*`/`X`/absent values at the end). `col` is a
/// fixed, cards-only column name — never user input. The integer-string guard is
/// backend-branched (SQLite `GLOB` vs Postgres POSIX `~`), so the CAST only ever
/// runs on a plain-integer value on both backends.
fn numeric_col_expr(col: &str, dialect: Dialect) -> SimpleExpr {
    Expr::cust(format!(
        "CASE WHEN {} THEN CAST({col} AS REAL) ELSE NULL END",
        dialect.integer_string_guard(col)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::card_model;
    use sea_orm::EntityTrait;

    /// A minimal, insertable card row whose only meaningful fields for the sort
    /// tests are its id and the two USD price columns.
    fn test_card(id: i32, usd: Option<&str>, usd_foil: Option<&str>) -> card::Model {
        card::Model {
            price_usd: usd.map(str::to_string),
            price_usd_foil: usd_foil.map(str::to_string),
            ..card_model(id)
        }
    }

    /// The price sort falls back to the foil price when a card has no regular USD
    /// price (some printings are foil-only) but still prefers the regular price
    /// when present, with unpriced cards parked last in either direction.
    #[tokio::test]
    async fn price_sort_falls_back_to_foil_when_no_regular_usd() {
        use sea_orm::{ActiveModelTrait, IntoActiveModel};

        let db = crate::test_support::migrated_memory_db().await;

        // 1: regular $5 (also a $50 foil — the regular price must win over it).
        // 2: foil-only $20.  3: foil-only $1.  4: fully unpriced.
        // 5: empty-string regular price + $8 foil — the `= ''` guard must treat the
        //    empty regular price as absent and fall through to the foil price.
        for c in [
            test_card(1, Some("5.00"), Some("50.00")),
            test_card(2, None, Some("20.00")),
            test_card(3, None, Some("1.00")),
            test_card(4, None, None),
            test_card(5, Some(""), Some("8.00")),
        ] {
            c.into_active_model()
                .insert(&db)
                .await
                .expect("insert card");
        }

        let ids = |rows: Vec<card::Model>| rows.iter().map(|r| r.id).collect::<Vec<_>>();

        // Effective price = regular USD (when non-empty), else foil. Desc: 2($20),
        // 5($8 via foil), 1($5), 3($1), then the unpriced 4 last. Card 1 sorts on
        // its $5 regular price, not its $50 foil — the fallback only applies when
        // the regular price is missing or empty.
        let desc = apply_card_sort(
            card::Entity::find(),
            SortField::Price,
            SortDir::Desc,
            false,
            Dialect::Sqlite,
        )
        .all(&db)
        .await
        .expect("query desc");
        assert_eq!(ids(desc), vec![2, 5, 1, 3, 4]);

        // Asc mirrors it, with the unpriced card still parked last (NULLS LAST).
        let asc = apply_card_sort(
            card::Entity::find(),
            SortField::Price,
            SortDir::Asc,
            false,
            Dialect::Sqlite,
        )
        .all(&db)
        .await
        .expect("query asc");
        assert_eq!(ids(asc), vec![3, 1, 5, 2, 4]);
    }

    /// `sort=wubrg` reads like a binder: the five mono colours in W-U-B-R-G order, then
    /// multicoloured, then colourless, lands last; each band by name, then set and collector
    /// number (numeric first). A multi-faced printing with no top-level colours files under its
    /// identity, a single-faced colourless card never does, and the order is total (an id
    /// tiebreak) — so it pages deterministically.
    #[tokio::test]
    async fn wubrg_sort_orders_like_a_binder() {
        use sea_orm::{ActiveModelTrait, IntoActiveModel};

        let db = crate::test_support::migrated_memory_db().await;

        let card = |id: i32,
                    name: &str,
                    colors: Option<&str>,
                    identity: Option<&str>,
                    type_line: &str,
                    set: &str,
                    number: &str| card::Model {
            name: name.into(),
            colors: colors.map(str::to_string),
            color_identity: identity.map(str::to_string),
            type_line: Some(type_line.into()),
            set_code: set.into(),
            collector_number: number.into(),
            collector_number_int: number
                .trim_end_matches(|c: char| !c.is_ascii_digit())
                .parse()
                .ok(),
            ..card_model(id)
        };

        for c in [
            card(
                1,
                "Forest",
                None,
                Some("G"),
                "Basic Land — Forest",
                "aaa",
                "1",
            ),
            card(2, "Sol Ring", None, None, "Artifact", "aaa", "2"),
            card(
                3,
                "Lightning Bolt",
                Some("R"),
                Some("R"),
                "Instant",
                "aaa",
                "3",
            ),
            card(
                4,
                "Counterspell",
                Some("U"),
                Some("U"),
                "Instant",
                "aaa",
                "4",
            ),
            card(
                5,
                "Swords to Plowshares",
                Some("W"),
                Some("W"),
                "Instant",
                "aaa",
                "5",
            ),
            card(
                6,
                "Llanowar Elves",
                Some("G"),
                Some("G"),
                "Creature — Elf",
                "aaa",
                "6",
            ),
            card(
                7,
                "Dark Ritual",
                Some("B"),
                Some("B"),
                "Instant",
                "aaa",
                "7",
            ),
            card(
                8,
                "Lightning Helix",
                Some("R,W"),
                Some("R,W"),
                "Instant",
                "aaa",
                "8",
            ),
            // A transforming DFC: no top-level colours, blue identity → the blue band.
            card(
                9,
                "Delver of Secrets // Insectile Aberration",
                None,
                Some("U"),
                "Creature — Human Wizard // Creature — Human Insect",
                "aaa",
                "9",
            ),
            // Devoid: colourless by its colours whatever its identity.
            card(
                10,
                "Eldrazi Devoid",
                None,
                Some("B"),
                "Creature — Eldrazi",
                "aaa",
                "10",
            ),
            // Same name in two printings: set, then collector number numerically (2 < 10).
            card(
                11,
                "Counterspell",
                Some("U"),
                Some("U"),
                "Instant",
                "bbb",
                "10",
            ),
            card(
                12,
                "Counterspell",
                Some("U"),
                Some("U"),
                "Instant",
                "bbb",
                "2",
            ),
            // `Artifact // Land` (Treasure Map): only the front face is read for the land
            // test, so this colourless card files with the colourless cards, not the lands.
            card(
                14,
                "Treasure Map // Treasure Cove",
                None,
                None,
                "Artifact // Land",
                "aaa",
                "14",
            ),
            // A front-face-land MDFC with a coloured identity bands by that identity.
            card(
                15,
                "Shatterskull Smashing // Shatterskull, the Hammer Pass",
                None,
                Some("R"),
                "Sorcery // Land",
                "aaa",
                "15",
            ),
            // A colourless front-face land: the lands band.
            card(
                16,
                "Westgate Ruins // Ruined Gate",
                None,
                None,
                "Land // Artifact",
                "aaa",
                "16",
            ),
            // A Scryfall `reversible_card` printing is stored with `type_line` and `colors`
            // both NULL — only its `X // X` name says it has faces — so it files under its
            // identity (red), not colourless.
            card::Model {
                type_line: None,
                ..card(
                    13,
                    "Reversible Bolt // Reversible Bolt",
                    None,
                    Some("R"),
                    "",
                    "aaa",
                    "13",
                )
            },
        ] {
            c.into_active_model()
                .insert(&db)
                .await
                .expect("insert card");
        }

        let db = &db;
        let ids = |dir| async move {
            apply_card_sort(
                card::Entity::find(),
                SortField::Wubrg,
                dir,
                false,
                Dialect::Sqlite,
            )
            .all(db)
            .await
            .expect("query")
            .iter()
            .map(|r| r.id)
            .collect::<Vec<_>>()
        };

        assert_eq!(
            ids(SortDir::Asc).await,
            vec![
                5, // W
                4, 12, 11, 9, // U: Counterspell ×3 (aaa, bbb #2, bbb #10), then Delver
                7, // B
                3, 13, 15, // R: Lightning Bolt, the reversible card, the MDFC
                6,  // G
                8,  // multicoloured
                10, 2, 14, // colourless by name: Eldrazi Devoid, Sol Ring, Treasure Map
                1, 16, // lands last: Forest, the colourless front-face land
            ]
        );
        // A reversed band order keeps each band's own name order.
        assert_eq!(
            ids(SortDir::Desc).await,
            vec![1, 16, 10, 2, 14, 8, 6, 3, 13, 15, 7, 4, 12, 11, 9, 5]
        );
        assert_eq!(SortField::parse("wubrg").unwrap(), SortField::Wubrg);
        assert_eq!(SortField::Wubrg.default_dir(), SortDir::Asc);
    }
}
