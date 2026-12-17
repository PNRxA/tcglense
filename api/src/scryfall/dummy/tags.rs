//! The offline seed's Tagger tags — art tags (issue #140) and oracle tags (issue #760) —
//! written through the same [`TagKind`] description the real ingest uses, so a dummy row
//! has exactly an ingested row's shape.

use chrono::Utc;
use sea_orm::{DatabaseConnection, EntityTrait, sea_query::OnConflict};

use super::super::GAME;
use super::super::ingest::IngestError;
use super::catalog;
use crate::scryfall::tags::{ArtTags, OracleTags, TagKind, TagMeta};

/// One fabricated Tagger tag in the offline seed: its stable id, slug, label, optional
/// description, how many targets it covers catalog-wide (`taggings_count` — the
/// relevance/specificity signal both the lookup and the card page's rarest-first ordering
/// read), and the targets (artworks / gameplay identities) it hangs off, **already
/// hierarchy-expanded** — a parent tag lists its children's targets too, exactly as the
/// ingest's expansion would have left them.
#[derive(Clone)]
struct DummyTag {
    scryfall_id: &'static str,
    slug: &'static str,
    label: &'static str,
    description: Option<&'static str>,
    taggings_count: i32,
    targets: Vec<String>,
}

fn tag(
    scryfall_id: &'static str,
    slug: &'static str,
    label: &'static str,
    description: Option<&'static str>,
    taggings_count: i32,
    targets: Vec<&'static str>,
) -> DummyTag {
    DummyTag {
        scryfall_id,
        slug,
        label,
        description,
        taggings_count,
        targets: targets.into_iter().map(str::to_string).collect(),
    }
}

/// Seed dummy Tagger art tags (issue #140) over the seeded artworks, so the `art:`
/// search filter, the art-tag autocomplete/browser, and the card page's "Artwork tags"
/// panel all work offline. The shape mirrors what the real ingest produces
/// post-expansion: the reprint pair's shared illustration carries a specific tag plus
/// the ancestors it expanded into (`relic` → `artifact-object` → `object`), and a second
/// artwork carries its own little chain. `taggings_count` widens up each chain, since
/// that's what makes a tag an ancestor — and it's what the card page orders by, so the
/// offline catalog exercises the specific-first cut and its "show more" too, not just a
/// two-chip stub. Returns the number of tag + mapping rows written.
pub(super) async fn seed_art_tags(db: &DatabaseConnection) -> Result<u64, IngestError> {
    let relic = catalog::REPRINT_ILLUSTRATION_ID;
    let base_one = catalog::BASE_ONE_ILLUSTRATION_ID;
    let tags = [
        // The reprinted relic's painting: a specific subject, then the chain of
        // progressively broader ancestors an ingest expansion would have added.
        tag(
            "dummy-art-tag-0001",
            "relic",
            "Relic",
            Some("Fabricated offline tag — real tags come from Scryfall's `art_tags` bulk data."),
            14,
            vec![relic],
        ),
        tag(
            "dummy-art-tag-0004",
            "carved-stone",
            "Carved Stone",
            None,
            61,
            vec![relic],
        ),
        tag(
            "dummy-art-tag-0005",
            "glowing-rune",
            "Glowing Rune",
            None,
            88,
            vec![relic],
        ),
        tag(
            "dummy-art-tag-0014",
            "altar",
            "Altar",
            None,
            96,
            vec![relic],
        ),
        tag(
            "dummy-art-tag-0006",
            "pedestal",
            "Pedestal",
            None,
            137,
            vec![relic],
        ),
        tag(
            "dummy-art-tag-0015",
            "moonlight",
            "Moonlight",
            None,
            248,
            vec![relic],
        ),
        tag(
            "dummy-art-tag-0007",
            "ruins",
            "Ruins",
            None,
            402,
            vec![relic],
        ),
        tag(
            "dummy-art-tag-0008",
            "gemstone",
            "Gemstone",
            None,
            515,
            vec![relic],
        ),
        tag(
            "dummy-art-tag-0016",
            "chain",
            "Chain",
            None,
            733,
            vec![relic],
        ),
        tag(
            "dummy-art-tag-0009",
            "stone",
            "Stone",
            None,
            1_240,
            vec![relic],
        ),
        tag(
            "dummy-art-tag-0017",
            "magic-symbol",
            "Magic Symbol",
            None,
            1_612,
            vec![relic],
        ),
        tag(
            "dummy-art-tag-0010",
            "artifact-object",
            "Artifact Object",
            None,
            2_806,
            vec![relic],
        ),
        tag(
            "dummy-art-tag-0011",
            "no-creature",
            "No Creature",
            None,
            4_130,
            vec![relic],
        ),
        tag(
            "dummy-art-tag-0002",
            "object",
            "Object",
            None,
            9_517,
            vec![relic],
        ),
        // A second artwork with its own chain, so `art:` provably narrows by artwork.
        tag(
            "dummy-art-tag-0003",
            "squirrel",
            "Squirrel",
            None,
            23,
            vec![base_one],
        ),
        tag(
            "dummy-art-tag-0012",
            "rodent",
            "Rodent",
            None,
            190,
            vec![base_one],
        ),
        tag(
            "dummy-art-tag-0013",
            "animal",
            "Animal",
            None,
            3_044,
            vec![base_one],
        ),
    ];
    let mut tags = tags.to_vec();
    tags.extend(artist_art_tags());
    upsert_tags::<ArtTags>(db, &tags).await
}

/// Art tags over the rest of the seeded paintings, leaning by artist so the artist statistics'
/// signature tags (and the art-tag counts) have real support offline: Ashgrove's paintings are
/// woodlands, Corvid's storm clouds, Brightwater's lanterns (a co-credit gets both of its
/// artists' subjects), with every fifth painting tagged `woodland` whoever painted it, so no
/// subject is one artist's alone. `landscape` and `light-source` are their expanded ancestors
/// (listing their children's artworks, as the ingest's expansion leaves them). The two
/// paintings the hand-written chains above tag are left out, so those stay exactly as pinned.
fn artist_art_tags() -> Vec<DummyTag> {
    let reserved = [
        catalog::REPRINT_ILLUSTRATION_ID,
        catalog::BASE_ONE_ILLUSTRATION_ID,
    ];
    let (mut woodland, mut storm, mut lantern, mut landscape, mut light) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (n, card) in catalog::dummy_cards().into_iter().enumerate() {
        // A double-faced card's artwork is its front face's (what `map_card` stores), painted
        // by the first artist its per-face credit names.
        let front_face = card
            .card_faces
            .iter()
            .flatten()
            .next()
            .and_then(|face| face.illustration_id.clone());
        let per_face = card.illustration_id.is_none() && front_face.is_some();
        let (Some(art), Some(credit)) = (card.illustration_id.or(front_face), card.artist) else {
            continue;
        };
        if reserved.contains(&art.as_str()) {
            continue;
        }
        let painters: Vec<&str> = if per_face {
            credit.split(" & ").take(1).collect()
        } else {
            credit.split(" & ").collect()
        };
        let by = |name: &str| painters.contains(&name);
        let is_woodland = by(catalog::ARTISTS[0].0) || n % 5 == 0;
        let is_storm = by(catalog::ARTISTS[1].0);
        if is_woodland {
            woodland.push(art.clone());
        }
        if is_storm {
            storm.push(art.clone());
        }
        if is_woodland || is_storm {
            landscape.push(art.clone());
        }
        if by(catalog::ARTISTS[2].0) {
            lantern.push(art.clone());
            light.push(art.clone());
        } else if n % 7 == 0 {
            // A light source that isn't a lantern, so the ancestor is strictly broader.
            light.push(art);
        }
    }
    let owned =
        |id: &'static str, slug: &'static str, label: &'static str, targets: Vec<String>| {
            DummyTag {
                scryfall_id: id,
                slug,
                label,
                description: None,
                // Scryfall-scale counts that widen up each chain, like the hand-written tags'.
                taggings_count: targets.len() as i32 * 41,
                targets,
            }
        };
    vec![
        owned("dummy-art-tag-0018", "woodland", "Woodland", woodland),
        owned("dummy-art-tag-0019", "storm-cloud", "Storm Cloud", storm),
        owned("dummy-art-tag-0020", "lantern", "Lantern", lantern),
        owned("dummy-art-tag-0021", "landscape", "Landscape", landscape),
        owned("dummy-art-tag-0022", "light-source", "Light Source", light),
    ]
}

/// Seed dummy Tagger oracle (function) tags (issue #760) over the seeded cards' gameplay
/// identities, so the `otag:` / `function:` search filters, the oracle-tag lookup and the
/// card page's oracle-tag read all work offline. Each tag sits on the cards whose dummy
/// rules text it describes, with two parent/child pairs to show the ingest-expanded
/// hierarchy — `removal` over `spot-removal` + `sweeper`, `ramp` over `mana-rock` (the
/// parents list their children's cards, as the expansion leaves them; the real Tagger
/// tree nests the same way):
///
/// | card (oracle id)                       | rules text              | tags                      |
/// |----------------------------------------|-------------------------|---------------------------|
/// | Dummy White Sentinel (`base-0001`)     | `{T}: Add {C}.`         | `ramp`                    |
/// | Dummy Blue Drake (`base-0002`)         | `Counter target spell.` | `counterspell`            |
/// | Dummy Black Golem (`base-0003`)        | destroy all creatures   | `sweeper`, `removal`      |
/// | Dummy Red Wraith (`base-0004`)         | upkeep: draw a card     | `card-draw`               |
/// | Dummy Green Phoenix (`base-0005`)      | `{T}: Add {C}{C}.`      | `mana-rock`, `ramp`       |
/// | Dummy White Elemental (`base-0006`)    | ETB: exile a creature   | `spot-removal`, `removal` |
/// | Dummy Reprinted Relic (both printings) | produces `{C}`          | `mana-rock`, `ramp`       |
///
/// `taggings_count`s are fabricated in Scryfall's proportions (a parent counts at least
/// its children), like the art seed's. Returns the number of tag + mapping rows written.
pub(super) async fn seed_oracle_tags(db: &DatabaseConnection) -> Result<u64, IngestError> {
    let [sentinel, drake, golem, wraith, phoenix, elemental] = catalog::BASE_ORACLE_IDS;
    let relic = catalog::REPRINT_ORACLE_ID;
    let tags = [
        tag(
            "dummy-oracle-tag-0001",
            "ramp",
            "ramp",
            Some(
                "Fabricated offline tag — real tags come from Scryfall's `oracle_tags` bulk \
                 data.",
            ),
            2_412,
            vec![sentinel, phoenix, relic],
        ),
        tag(
            "dummy-oracle-tag-0002",
            "mana-rock",
            "mana rock",
            Some("Artifacts that tap for mana."),
            118,
            vec![phoenix, relic],
        ),
        tag(
            "dummy-oracle-tag-0003",
            "removal",
            "removal",
            None,
            7_960,
            vec![golem, elemental],
        ),
        tag(
            "dummy-oracle-tag-0004",
            "spot-removal",
            "spot removal",
            None,
            5_554,
            vec![elemental],
        ),
        tag(
            "dummy-oracle-tag-0005",
            "sweeper",
            "sweeper",
            None,
            727,
            vec![golem],
        ),
        tag(
            "dummy-oracle-tag-0006",
            "card-draw",
            "card draw",
            None,
            1_838,
            vec![wraith],
        ),
        tag(
            "dummy-oracle-tag-0007",
            "counterspell",
            "counterspell",
            None,
            98,
            vec![drake],
        ),
    ];
    upsert_tags::<OracleTags>(db, &tags).await
}

/// Write `tags` into `K`'s two tables. **Upsert-only** like the rest of the dummy seed
/// (never deletes — the module contract): keyed on the same unique indexes the real
/// ingest's tables carry (`(game, slug)` / `(game, tag_slug, <join id>)`), so a reseed
/// overwrites its own tags and leaves anything else alone. Returns the rows written.
async fn upsert_tags<K: TagKind>(
    db: &DatabaseConnection,
    tags: &[DummyTag],
) -> Result<u64, IngestError> {
    let now = Utc::now();
    let tag_models: Vec<<K::Tag as EntityTrait>::ActiveModel> = tags
        .iter()
        .map(|t| {
            K::tag_model(
                GAME,
                TagMeta {
                    scryfall_id: t.scryfall_id,
                    slug: t.slug,
                    label: t.label,
                    description: t.description,
                    count: t.taggings_count,
                },
                now,
            )
        })
        .collect();
    let mapping_models: Vec<<K::Mapping as EntityTrait>::ActiveModel> = tags
        .iter()
        .flat_map(|t| {
            t.targets
                .iter()
                .map(|target| K::mapping_model(GAME, t.slug.to_string(), target.to_string()))
        })
        .collect();

    let total = (tag_models.len() + mapping_models.len()) as u64;
    let tag_cols = K::tag_columns();
    let mapping_cols = K::mapping_columns();
    K::Tag::insert_many(tag_models)
        .on_conflict(
            OnConflict::columns([tag_cols.game, tag_cols.slug])
                .update_columns([
                    tag_cols.scryfall_id,
                    tag_cols.label,
                    tag_cols.description,
                    tag_cols.count,
                ])
                .to_owned(),
        )
        .exec_without_returning(db)
        .await?;
    K::Mapping::insert_many(mapping_models)
        .on_conflict(
            OnConflict::columns([
                mapping_cols.game,
                mapping_cols.tag_slug,
                mapping_cols.target,
            ])
            .do_nothing()
            .to_owned(),
        )
        .exec_without_returning(db)
        .await?;
    Ok(total)
}
