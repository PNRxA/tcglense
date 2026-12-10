//! The uncorrelated search-leaf and fold rewrites against **verbatim reference copies of the
//! shapes they replaced**: same rows (and for the universal search's card leg, same rows in the
//! same order) — SQLite in `tests` below, Postgres in
//! `integration_pg::search_rewrites_match_their_originals_on_pg`, where the Postgres-only arms
//! (the regex subject, the `unique:` fold, the card leg's pushed-down ranking) actually differ.
//!
//! - `prints`/`sets`/`papersets` (`scryfall::search::compile::sets::sibling_count`): the
//!   correlated per-row count → a `CASE` whose fixed-count branches (orphaned holding = 0,
//!   NULL `oracle_id` = 1) are literals and whose `ELSE` is a grouped `oracle_id IN (…)`;
//! - the foil-★ arm (`scryfall::has_folded_foil_variant`): a correlated `EXISTS` →
//!   `cards.id IN (…)`;
//! - the Postgres regex leaf on a trigram-indexed column: `COALESCE(col, '') ~*` →
//!   `LOWER(COALESCE(col, '')) ~*`;
//! - the Postgres `unique:` fold ([`super::fold_unique_by`]): `MIN(id)` per
//!   `COALESCE(key, '#'||id)` → `MIN(id)` per non-NULL key, `OR key IS NULL`;
//! - the card leg ([`super::fold_by_name_ranked`]): the fold, then order + limit → order and
//!   limit pushed into the fold.
//!
//! The leaves run over a holdings-shaped LEFT JOIN of `cards` (with orphaned holdings, whose
//! every `cards.*` is NULL) as well as over the catalog, plain and negated, because the
//! collection and wish-list listings share the search compiler. The fixture also holds a
//! `reversible_card` printing, pinned as a full member of its card's oracle group (issue #769).

use std::collections::HashMap;

use sea_orm::sea_query::{
    Alias, Expr, Func, JoinType, PostgresQueryBuilder, Query, SimpleExpr, SqliteQueryBuilder,
};
use sea_orm::{
    ActiveModelTrait, Condition, ConnectionTrait, DatabaseConnection, IntoActiveModel, QueryFilter,
    QueryOrder, QuerySelect, QueryTrait, Select, Statement,
};

use crate::db::Dialect;
use crate::entities::card;
use crate::scryfall::search::{cust_vals, parse};

const NAMES: [&str; 13] = [
    "Sol Ring",
    "Parasol Ring",
    "Ring of Sol",
    "Arcane Signet",
    "Of One Mind",
    "Xenagos, the Reveler",
    "Lightning Bolt",
    "Shivan Dragon",
    "Llanowar Elves",
    "Arcbound Ravager",
    "A Display of Power",
    "Solemn Simulacrum",
    "Legends' Ring",
];
const TYPES: [&str; 4] = [
    "Artifact",
    "Legendary Creature — Dragon",
    "Creature — Elf Druid",
    "Instant",
];
const TEXTS: [Option<&str>; 5] = [
    Some("{T}: Add {C}{C}."),
    Some("Whenever another creature you control dies, draw a card."),
    Some("Flying\nDraw two cards. DESTROY target creature."),
    None,
    Some("Lightning Bolt deals 3 damage to any target. 2/2"),
];
const SETS: [&str; 4] = ["cmr", "leg", "sld", "m21"];

/// The set map the universal search's handler holds (`code → name`).
fn set_names() -> HashMap<String, String> {
    HashMap::from([
        ("cmr".to_string(), "Commander Legends".to_string()),
        ("leg".to_string(), "Legends".to_string()),
        ("sld".to_string(), "Secret Lair Drop".to_string()),
        ("m21".to_string(), "Core Set 2021".to_string()),
    ])
}

/// A deterministic pseudo-random catalog (two games, shared names across sets, shared and
/// NULL `oracle_id`s and `illustration_id`s, folded stars with treatments) plus a
/// holdings-shaped table `h` with three orphaned rows.
pub(crate) async fn seed(db: &DatabaseConnection) {
    let mut state: u64 = 0x5eed;
    let mut next = |m: u64| {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 33) % m
    };
    let treatments = [
        None,
        Some("rainbowfoil"),
        Some("surgefoil,boosterfun"),
        Some(""),
    ];
    for id in 1..=150i32 {
        let name = NAMES[next(NAMES.len() as u64) as usize];
        let oracle = match next(10) {
            9 => None,
            // Mostly the name's own oracle id, sometimes a stray one.
            8 => Some(format!("o-stray-{}", next(3))),
            _ => Some(format!("o-{name}")),
        };
        let folded = (id % 11 == 0).then(|| (next(id as u64 - 1) + 1) as i32);
        card::Model {
            game: if next(12) == 0 { "ygo" } else { "mtg" }.into(),
            name: name.into(),
            oracle_id: oracle,
            illustration_id: (next(6) != 0).then(|| format!("art-{}", next(9))),
            set_code: SETS[next(4) as usize].into(),
            collector_number: if next(5) == 0 {
                format!("{}a", next(150))
            } else {
                next(150).to_string()
            },
            type_line: Some(TYPES[next(4) as usize].into()),
            oracle_text: TEXTS[next(5) as usize].map(str::to_owned),
            finishes: Some(
                if next(3) == 0 {
                    "nonfoil,foil"
                } else {
                    "nonfoil"
                }
                .into(),
            ),
            folded_onto_id: folded,
            promo_types: treatments[next(4) as usize].map(str::to_owned),
            ..crate::test_support::card_model(id)
        }
        .into_active_model()
        .reset_all()
        .insert(db)
        .await
        .expect("insert card");
    }
    // Pin a couple of rows the set/number arms must find.
    // Two printings of one name at #129 in `cmr` and `leg` — `leg` is a code *and* a
    // substring of "Commander Legends", so `leg 129` must reach the `leg` one only (a code word
    // confines the number beside it to its own set) while `legends 129` reaches both.
    for (id, set, number, name) in [
        (151, "cmr", "129", "Sol Ring"),
        (152, "cmr", "12", "Sol Ring"),
        (153, "cmr", "129", "Probe Relic"),
        (154, "leg", "129", "Probe Relic"),
    ] {
        card::Model {
            name: name.into(),
            oracle_id: Some(format!("o-{name}")),
            set_code: set.into(),
            collector_number: number.into(),
            ..crate::test_support::card_model(id)
        }
        .into_active_model()
        .reset_all()
        .insert(db)
        .await
        .expect("insert card");
    }
    // A `reversible_card` printing (issue #769): its own `X // X` name, no top-level type line,
    // and the oracle id of the card on its faces — "Sol Ring"'s, as the mapper stores it.
    card::Model {
        name: "Sol Ring // Sol Ring".into(),
        oracle_id: Some("o-Sol Ring".into()),
        layout: Some("reversible_card".into()),
        set_code: "sld".into(),
        collector_number: "1512".into(),
        ..crate::test_support::card_model(REVERSIBLE_ID)
    }
    .into_active_model()
    .reset_all()
    .insert(db)
    .await
    .expect("insert card");
    db.execute_unprepared("CREATE TABLE h (k INTEGER PRIMARY KEY, card_id INTEGER NOT NULL)")
        .await
        .unwrap();
    db.execute_unprepared("INSERT INTO h (k, card_id) SELECT id, id FROM cards")
        .await
        .unwrap();
    db.execute_unprepared(
        "INSERT INTO h (k, card_id) VALUES (1001, 5001), (1002, 5002), (1003, 5003)",
    )
    .await
    .unwrap();
}

/// The holdings keys a condition keeps over `h LEFT JOIN cards`, scoped to one game the way
/// every surface is before its search condition.
async fn holding_keys(db: &DatabaseConnection, dialect: Dialect, cond: Condition) -> Vec<i64> {
    let col = |t: &str, c: &str| Expr::col((Alias::new(t), Alias::new(c)));
    let mut select = Query::select();
    select
        .column((Alias::new("h"), Alias::new("k")))
        .from(Alias::new("h"))
        .join(
            JoinType::LeftJoin,
            Alias::new("cards"),
            col("cards", "id").equals((Alias::new("h"), Alias::new("card_id"))),
        )
        .cond_where(
            Condition::all()
                .add(
                    Condition::any()
                        .add(col("cards", "game").eq("mtg"))
                        .add(col("cards", "id").is_null()),
                )
                .add(cond),
        )
        .order_by((Alias::new("h"), Alias::new("k")), sea_orm::Order::Asc);
    let (sql, values) = match dialect {
        Dialect::Sqlite => select.build(SqliteQueryBuilder),
        Dialect::Postgres => select.build(PostgresQueryBuilder),
    };
    db.query_all(Statement::from_sql_and_values(
        db.get_database_backend(),
        sql,
        values,
    ))
    .await
    .expect("holdings query")
    .iter()
    .map(|row| {
        // `k` is INTEGER: i64 on SQLite, i32 on Postgres.
        row.try_get::<i64>("", "k")
            .or_else(|_| row.try_get::<i32>("", "k").map(i64::from))
            .unwrap()
    })
    .collect()
}

/// Card ids of a card query, in the query's own order.
async fn ids(db: &DatabaseConnection, query: Select<card::Entity>) -> Vec<i32> {
    query
        .select_only()
        .column(card::Column::Id)
        .into_tuple::<i32>()
        .all(db)
        .await
        .expect("card query")
}

fn reference(dialect: Dialect, sql: String, values: Vec<sea_orm::Value>) -> Condition {
    Condition::all().add(cust_vals(dialect, sql, values))
}

/// The leaves: `prints`/`sets` and the foil-★ arm (both backends), and the regex subject
/// (Postgres' form; SQLite's is unchanged, so it is compared against itself there).
async fn assert_leaves_match(db: &DatabaseConnection, dialect: Dialect) -> usize {
    let mut checked = 0;
    for (key, agg) in [
        ("prints", "COUNT(*)"),
        ("sets", "COUNT(DISTINCT c2.set_code)"),
        ("papersets", "COUNT(DISTINCT c2.set_code)"),
    ] {
        for (op, op_sql) in [
            (":", "="),
            ("=", "="),
            ("!=", "<>"),
            (">", ">"),
            (">=", ">="),
            ("<", "<"),
            ("<=", "<="),
        ] {
            for n in [0i64, 1, 2, 3, 5, 20] {
                let q = format!("{key}{op}{n}");
                let old = reference(
                    dialect,
                    format!(
                        "(SELECT {agg} FROM cards c2 WHERE c2.game = ? AND \
                         ((cards.oracle_id IS NOT NULL AND c2.oracle_id = cards.oracle_id) \
                          OR (cards.oracle_id IS NULL AND c2.id = cards.id))) {op_sql} ?"
                    ),
                    vec!["mtg".into(), n.into()],
                );
                let new = parse(&q, dialect).expect("parses");
                let negated = parse(&format!("-{q}"), dialect).expect("parses");
                let composed = parse(&format!("({q} or t:dragon) -o:flying"), dialect).unwrap();
                let old_composed = Condition::all()
                    .add(
                        Condition::any()
                            .add(old.clone())
                            .add(parse("t:dragon", dialect).unwrap()),
                    )
                    .add(parse("-o:flying", dialect).unwrap());
                assert_eq!(
                    holding_keys(db, dialect, new).await,
                    holding_keys(db, dialect, old.clone()).await,
                    "{q}"
                );
                assert_eq!(
                    holding_keys(db, dialect, negated).await,
                    holding_keys(db, dialect, old.not()).await,
                    "-{q}"
                );
                assert_eq!(
                    holding_keys(db, dialect, composed).await,
                    holding_keys(db, dialect, old_composed).await,
                    "({q} or t:dragon) -o:flying"
                );
                checked += 3;
            }
        }
    }
    // The fixed-count branches are exercised, not just compared: `prints=0` is exactly the
    // orphaned holdings (count 0 — no card row), and `prints=1` / `sets=1` keep the NULL-oracle
    // cards (count 1) — under the `CASE` and under the correlated original alike.
    let orphans = vec![1001, 1002, 1003];
    assert_eq!(
        holding_keys(db, dialect, parse("prints=0", dialect).unwrap()).await,
        orphans
    );
    let null_oracle: Vec<i64> = {
        let rows = db
            .query_all(Statement::from_string(
                db.get_database_backend(),
                "SELECT id FROM cards WHERE game = 'mtg' AND oracle_id IS NULL ORDER BY id",
            ))
            .await
            .unwrap();
        rows.iter()
            .map(|row| {
                row.try_get::<i64>("", "id")
                    .or_else(|_| row.try_get::<i32>("", "id").map(i64::from))
                    .unwrap()
            })
            .collect()
    };
    assert!(!null_oracle.is_empty(), "the fixture has NULL-oracle cards");
    for (q, orphans_kept) in [
        ("prints=1", false),
        ("sets=1", false),
        ("prints<=1", true),
        ("-prints>1", true),
    ] {
        let kept = holding_keys(db, dialect, parse(q, dialect).unwrap()).await;
        assert!(
            null_oracle.iter().all(|id| kept.contains(id)),
            "{q}: {kept:?}"
        );
        assert!(
            orphans.iter().all(|k| kept.contains(k) == orphans_kept),
            "{q}: {kept:?}"
        );
    }
    for promo in [
        None,
        Some("rainbowfoil"),
        Some("surgefoil"),
        Some("galaxyfoil"),
    ] {
        let (extra, values): (&str, Vec<sea_orm::Value>) = match promo {
            None => ("", vec![]),
            Some(token) => (
                " AND (',' || LOWER(COALESCE(fv.promo_types, '')) || ',') LIKE ? ESCAPE '\\'",
                vec![format!("%,{token},%").into()],
            ),
        };
        let old = reference(
            dialect,
            format!(
                "EXISTS (SELECT 1 FROM cards AS fv WHERE fv.folded_onto_id IS NOT NULL \
                 AND fv.folded_onto_id = cards.id{extra})"
            ),
            values,
        );
        let new = Condition::all().add(crate::scryfall::has_folded_foil_variant(dialect, promo));
        let old_rows = holding_keys(db, dialect, old.clone()).await;
        assert_eq!(
            holding_keys(db, dialect, new.clone()).await,
            old_rows,
            "{promo:?}"
        );
        assert_eq!(
            holding_keys(db, dialect, new.not()).await,
            holding_keys(db, dialect, old.not()).await,
            "not {promo:?}"
        );
        if promo.is_none() {
            assert!(!old_rows.is_empty(), "the fixture folds stars");
        }
        checked += 2;
    }
    // And the whole `is:` leaves, plain and negated, still parse and run.
    for q in ["is:foil", "-is:foil", "is:rainbowfoil", "not:foil set:sld"] {
        holding_keys(db, dialect, parse(q, dialect).unwrap()).await;
    }
    for (key, col) in [("name", "name"), ("t", "type_line"), ("o", "oracle_text")] {
        for pattern in [
            "^sol",
            "RING$",
            "whenever .* dies",
            "draw (a|two) cards?",
            "DESTROY TARGET",
            "\\{t\\}",
            "[0-9]+\\/[0-9]+",
            "[A-Z]",
            "^$",
            "x",
            ".*",
            "^legendary creature",
            "dragon$",
            "\\d+",
        ] {
            let q = format!("{key}:/{pattern}/");
            let old = reference(
                dialect,
                format!("COALESCE({col}, '') {} ?", dialect.regex_operator()),
                vec![dialect.regex_pattern(pattern).into()],
            );
            let new = parse(&q, dialect).expect("parses");
            let negated = parse(&format!("-{q}"), dialect).expect("parses");
            assert_eq!(
                holding_keys(db, dialect, new).await,
                holding_keys(db, dialect, old.clone()).await,
                "{q}"
            );
            assert_eq!(
                holding_keys(db, dialect, negated).await,
                holding_keys(db, dialect, old.not()).await,
                "-{q}"
            );
            checked += 2;
        }
    }
    checked
}

/// The `unique:` fold the Postgres arm replaced, verbatim (SQLite's arm is unchanged).
fn legacy_fold(
    query: Select<card::Entity>,
    key: card::Column,
    dialect: Dialect,
) -> Select<card::Entity> {
    match dialect {
        Dialect::Sqlite => super::fold_unique_by(query, key, dialect),
        Dialect::Postgres => {
            use sea_orm::IdenStatic;
            let group_key = Expr::cust(format!(
                "COALESCE(cards.{}, '#' || CAST(cards.id AS TEXT))",
                key.as_str()
            ));
            let min_ids = query
                .clone()
                .select_only()
                .expr(Func::min(Expr::col((card::Entity, card::Column::Id))))
                .group_by(group_key)
                .into_query();
            query.filter(Expr::col((card::Entity, card::Column::Id)).in_subquery(min_ids))
        }
    }
}

async fn assert_unique_folds_match(db: &DatabaseConnection, dialect: Dialect) -> usize {
    let mut checked = 0;
    for filter in [
        "",
        "t:dragon",
        "-t:creature",
        "set:sld",
        "t:dragon or set:cmr",
        "prints>=2",
        "is:foil",
        "o:/draw/",
        "-sets>2",
    ] {
        for key in [
            card::Column::OracleId,
            card::Column::IllustrationId,
            card::Column::Name,
        ] {
            let mut base = super::catalog_cards("mtg");
            if !filter.is_empty() {
                base = base.filter(parse(filter, dialect).expect("parses"));
            }
            let sorted = |q: Select<card::Entity>| q.order_by_asc(card::Column::Id);
            let new = ids(
                db,
                sorted(super::fold_unique_by(base.clone(), key, dialect)),
            )
            .await;
            let old = ids(db, sorted(legacy_fold(base, key, dialect))).await;
            if dialect == Dialect::Postgres {
                // `MIN(id)` per group in both shapes: the very same representatives.
                assert_eq!(new, old, "{filter:?} by {key:?}");
            } else {
                // SQLite's arm is the unchanged `GROUP BY` (arbitrary representative).
                assert_eq!(new.len(), old.len(), "{filter:?} by {key:?}");
            }
            checked += 1;
        }
    }
    checked
}

/// The card leg: the pushed-down ranking returns the same rows in the same order as the
/// fold-then-rank shape, for every arm of the match (name only, set word, set + number, a
/// term naming a set, 1–2 character terms) and several limits.
async fn assert_card_leg_matches(db: &DatabaseConnection, dialect: Dialect) -> usize {
    let sets = set_names();
    let mut checked = 0;
    let mut non_empty = 0;
    for term in [
        "sol ring",
        "ring",
        "sol ring cmr",
        "sol cmr",
        "ring legends",
        "sol ring leg",
        "cmr 129",
        "cmr 12",
        "leg 129",
        "legends 129",
        "probe leg 129",
        "sol 12a cmr",
        "legends",
        "commander legends",
        "secret lair",
        "a",
        "ar",
        "of",
        "x",
        "s",
        "ri ng",
        "dragon",
        "zzz",
    ] {
        for limit in [1u64, 3, 7, 50] {
            let new = ids(
                db,
                super::card_name_search_query("mtg", term, limit, dialect, &sets).unwrap(),
            )
            .await;
            let (query, order) =
                super::card_name_search_parts("mtg", term, dialect, &sets).unwrap();
            let old = order
                .into_iter()
                .fold(
                    legacy_fold(query, card::Column::Name, dialect),
                    |q, key: SimpleExpr| q.order_by_asc(key),
                )
                .order_by_asc(card::Column::Id)
                .limit(limit);
            let old = ids(db, old).await;
            if dialect == Dialect::Postgres {
                assert_eq!(new, old, "{term:?} limit {limit}");
            } else {
                assert_eq!(new.len(), old.len(), "{term:?} limit {limit}");
            }
            if !new.is_empty() {
                non_empty += 1;
            }
            checked += 1;
        }
    }
    assert!(
        non_empty >= 60,
        "the fixture answers most terms: {non_empty}"
    );
    // Main's exact-code rule, through the fold: `leg 129`'s number sits in `leg` alone, so
    // "Probe Relic" is represented by its `leg` printing (154), never the `cmr` one (153) that
    // `leg` only reaches by name; `legends` is no code, so `legends 129` reaches both and the
    // fold keeps `MIN(id)` (on Postgres; SQLite's representative is arbitrary).
    let probe_ids = |rows: Vec<i32>| -> Vec<i32> {
        rows.into_iter()
            .filter(|id| [153, 154].contains(id))
            .collect()
    };
    for (term, expected) in [("leg 129", vec![154]), ("probe leg 129", vec![154])] {
        let rows = ids(
            db,
            super::card_name_search_query("mtg", term, 50, dialect, &sets).unwrap(),
        )
        .await;
        assert_eq!(probe_ids(rows), expected, "{term}");
    }
    let rows = ids(
        db,
        super::card_name_search_query("mtg", "legends 129", 50, dialect, &sets).unwrap(),
    )
    .await;
    let probe = probe_ids(rows);
    assert_eq!(probe.len(), 1, "one row per name: {probe:?}");
    if dialect == Dialect::Postgres {
        assert_eq!(probe, vec![153]);
    }
    checked
}

/// The seeded `reversible_card` printing's id (see [`seed`]).
const REVERSIBLE_ID: i32 = 155;

/// Ids (as the holdings keys read them) a raw `SELECT id FROM cards WHERE …` returns.
async fn card_ids_where(db: &DatabaseConnection, filter: &str) -> Vec<i64> {
    db.query_all(Statement::from_string(
        db.get_database_backend(),
        format!("SELECT id FROM cards WHERE {filter} ORDER BY id"),
    ))
    .await
    .unwrap()
    .iter()
    .map(|row| {
        row.try_get::<i64>("", "id")
            .or_else(|_| row.try_get::<i32>("", "id").map(i64::from))
            .unwrap()
    })
    .collect()
}

/// The decided behaviour for a reversible printing (issue #769), beyond the shapes agreeing:
/// carrying its card's `oracle_id`, it is a full member of that card's group — `prints` /
/// `sets` count it with its card (never the NULL-oracle fixed count of 1), and `unique:cards`
/// folds it into the card's one row — while a row with no oracle id anywhere keeps the fixed
/// count and its own `unique:` group.
async fn assert_reversible_joins_its_group(db: &DatabaseConnection, dialect: Dialect) {
    let group = card_ids_where(db, "game = 'mtg' AND oracle_id = 'o-Sol Ring'").await;
    assert!(group.contains(&i64::from(REVERSIBLE_ID)));
    let prints = group.len();
    assert!(prints > 1, "the reversible printing has siblings");
    let sets = db
        .query_one(Statement::from_string(
            db.get_database_backend(),
            "SELECT COUNT(DISTINCT set_code) AS n FROM cards \
             WHERE game = 'mtg' AND oracle_id = 'o-Sol Ring'",
        ))
        .await
        .unwrap()
        .map(|row| {
            row.try_get::<i64>("", "n")
                .or_else(|_| row.try_get::<i32>("", "n").map(i64::from))
                .unwrap()
        })
        .unwrap();
    let keeps = |q: String| async move {
        holding_keys(db, dialect, parse(&q, dialect).unwrap())
            .await
            .contains(&i64::from(REVERSIBLE_ID))
    };
    assert!(keeps(format!("prints={prints}")).await);
    assert!(keeps(format!("sets={sets}")).await);
    assert!(!keeps("prints=1".to_string()).await);
    // Every printing of the card answers the same count, the reversible one included.
    let same = holding_keys(
        db,
        dialect,
        parse(&format!("prints={prints}"), dialect).unwrap(),
    )
    .await;
    assert!(group.iter().all(|id| same.contains(id)), "{same:?}");

    // `unique:cards`: one row for the whole group, and every NULL-oracle catalog row its own.
    let folded: Vec<i64> = ids(
        db,
        super::fold_unique_by(super::catalog_cards("mtg"), card::Column::OracleId, dialect),
    )
    .await
    .into_iter()
    .map(i64::from)
    .collect();
    let listed_group = card_ids_where(
        db,
        "game = 'mtg' AND oracle_id = 'o-Sol Ring' AND folded_onto_id IS NULL",
    )
    .await;
    assert!(listed_group.contains(&i64::from(REVERSIBLE_ID)));
    assert_eq!(
        folded.iter().filter(|id| listed_group.contains(id)).count(),
        1,
        "the reversible printing folds into its card: {folded:?}"
    );
    if dialect == Dialect::Postgres {
        // `MIN(id)` represents the group, so the older printing — not the reversible one.
        assert!(folded.contains(&listed_group[0]));
    }
    let null_listed = card_ids_where(
        db,
        "game = 'mtg' AND oracle_id IS NULL AND folded_onto_id IS NULL",
    )
    .await;
    assert!(
        !null_listed.is_empty(),
        "the fixture lists NULL-oracle cards"
    );
    assert!(
        null_listed.iter().all(|id| folded.contains(id)),
        "a NULL-oracle row is its own group"
    );
}

/// Every comparison above, on one seeded database.
pub(crate) async fn assert_rewrites_match(db: &DatabaseConnection, dialect: Dialect) {
    let leaves = assert_leaves_match(db, dialect).await;
    assert_eq!(leaves, 3 * 7 * 6 * 3 + 4 * 2 + 3 * 14 * 2);
    assert_eq!(assert_unique_folds_match(db, dialect).await, 9 * 3);
    assert_eq!(assert_card_leg_matches(db, dialect).await, 23 * 4);
    assert_reversible_joins_its_group(db, dialect).await;
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn rewrites_match_their_originals_on_sqlite() {
        let db = crate::test_support::migrated_memory_db().await;
        super::seed(&db).await;
        super::assert_rewrites_match(&db, crate::db::Dialect::Sqlite).await;
    }
}
