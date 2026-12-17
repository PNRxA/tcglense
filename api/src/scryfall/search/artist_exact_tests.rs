//! The `a=` leaf (one whole credited artist, `compile/artist.rs`) against real rows: which
//! printings each name finds — SQLite in `tests` below, Postgres in
//! `integration_pg::artist_exact_leaf_matches_on_pg` (whose `LOWER()` and `LIKE` differ).
//! Every case is also run negated, so `-a=` is pinned as the exact complement (the leaf is
//! total: a NULL credit is neither found nor lost).

use std::collections::BTreeSet;

use sea_orm::{ActiveModelTrait, DatabaseConnection, EntityTrait, IntoActiveModel, QueryFilter};

use crate::db::Dialect;
use crate::entities::card;
use crate::scryfall::search::parse;

/// `(id, credit, artist_ids)` — the rows each case below names by id.
const ROWS: &[(i32, Option<&str>, Option<&str>)] = &[
    (1, Some("Ann Lee"), Some("id-ann")),
    // The substring neighbour: contains "Ann Lee", is not her.
    (2, Some("Joann Lee"), Some("id-joann")),
    // A co-credit: both artists, each one id.
    (3, Some("Ann Lee & Bo Chen"), Some("id-ann,id-bo")),
    // Face credits: one artist per face.
    (4, Some("Bo Chen // Ann Lee"), Some("id-bo,id-ann")),
    // A duo credited under one name with one id — one artist whose name holds the ampersand.
    (5, Some("Greg & Tim Hildebrandt"), Some("id-duo")),
    (6, Some("Tim Hildebrandt"), Some("id-tim")),
    // LIKE and regex metacharacters, quotes and apostrophes are plain text.
    (7, Some("100% Real_Art"), None),
    (8, Some("1000 Real Art"), None),
    (9, Some("D'Angelo \"Dee\" Cruz"), Some("id-dee")),
    (10, Some("Ma.k (Studio) [x]+"), Some("id-mak")),
    (11, Some("Mark (Studio) [x]+"), Some("id-mark")),
    (12, None, None),
    (13, Some(""), None),
    // A co-credit whose names are a substring pair of one another.
    (14, Some("Lee & Ann Lee"), Some("id-lee,id-ann")),
    // A non-ASCII capital: each backend folds the typed name the way its own `LOWER()` does.
    (15, Some("Émile Dupont"), Some("id-emile")),
];

/// `(query, ids it must find)`.
const CASES: &[(&str, &[i32])] = &[
    // The substring neighbour is out; every whole credit of hers is in.
    (r#"a="Ann Lee""#, &[1, 3, 4, 14]),
    (r#"a="Joann Lee""#, &[2]),
    // Case and whitespace don't matter (the stored credit is single-spaced).
    (r#"artist="  ann   LEE ""#, &[1, 3, 4, 14]),
    // A co-credit is found by each of its artists, and by the credit itself.
    (r#"a="Bo Chen""#, &[3, 4]),
    (r#"a="Ann Lee & Bo Chen""#, &[3]),
    // ` // ` and ` & ` are one separator: a run of whole parts in either spelling.
    (r#"a="Bo Chen // Ann Lee""#, &[4]),
    (r#"a="Bo Chen & Ann Lee""#, &[4]),
    // The one-id duo: its own name finds it; so does a half of it (the documented edge —
    // a string leaf can't read the id count), but never a mere substring of a part.
    (r#"a="Greg & Tim Hildebrandt""#, &[5]),
    (r#"a="Tim Hildebrandt""#, &[5, 6]),
    (r#"a="Hildebrandt""#, &[]),
    // `Lee` is a whole part of #14 only — never the "Lee" inside "Ann Lee".
    (r#"a=Lee"#, &[14]),
    // Metacharacters are literal.
    (r#"a="100% Real_Art""#, &[7]),
    (r#"a="100% real_art""#, &[7]),
    (r#"a="D'Angelo \"Dee\" Cruz""#, &[9]),
    (r#"a="Ma.k (Studio) [x]+""#, &[10]),
    (r#"a="ÉMILE DUPONT""#, &[15]),
    // A regex is still a regex under `=` (here both `Ma.k` and `Mark` match).
    (r#"a=/^ma.k \(studio\)/"#, &[10, 11]),
    // The substring leaf is unchanged: it still finds the neighbour.
    (r#"a:"Ann Lee""#, &[1, 2, 3, 4, 14]),
];

pub(crate) async fn seed(db: &DatabaseConnection) {
    for &(id, artist, ids) in ROWS {
        card::Model {
            artist: artist.map(str::to_owned),
            artist_ids: ids.map(str::to_owned),
            ..crate::test_support::card_model(id)
        }
        .into_active_model()
        .reset_all()
        .insert(db)
        .await
        .expect("insert card");
    }
}

async fn ids(db: &DatabaseConnection, query: &str, dialect: Dialect) -> BTreeSet<i32> {
    let cond = parse(query, dialect).unwrap_or_else(|e| panic!("{query}: {e}"));
    card::Entity::find()
        .filter(cond)
        .all(db)
        .await
        .unwrap_or_else(|e| panic!("{query}: {e}"))
        .into_iter()
        .map(|c| c.id)
        .collect()
}

pub(crate) async fn assert_artist_cases(db: &DatabaseConnection, dialect: Dialect) {
    let all: BTreeSet<i32> = ROWS.iter().map(|r| r.0).collect();
    for &(query, expected) in CASES {
        let expected: BTreeSet<i32> = expected.iter().copied().collect();
        assert_eq!(
            ids(db, query, dialect).await,
            expected,
            "{dialect:?} {query}"
        );
        let negated = format!("-{query}");
        let complement: BTreeSet<i32> = all.difference(&expected).copied().collect();
        assert_eq!(
            ids(db, &negated, dialect).await,
            complement,
            "{dialect:?} {negated}"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_exact_artist_leaf_finds_whole_credited_artists_on_sqlite() {
        let db = crate::test_support::migrated_memory_db().await;
        seed(&db).await;
        assert_artist_cases(&db, Dialect::Sqlite).await;
    }

    #[test]
    fn an_empty_exact_artist_is_refused() {
        let err = parse(r#"a="   ""#, Dialect::Sqlite).unwrap_err();
        assert!(
            err.to_string().contains("an artist name is required"),
            "{err}"
        );
    }

    #[test]
    fn the_exact_artist_takes_only_colon_and_equals() {
        for op in ["!=", ">", "<="] {
            let err = parse(&format!("a{op}ann"), Dialect::Sqlite).unwrap_err();
            assert!(err.to_string().contains("does not support"), "{op}: {err}");
        }
    }
}
