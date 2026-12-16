//! The pure art-tag fold: the catalog's artworks ([`Catalog`]) and each tag's member artworks
//! in, the most common subjects, the broad categories and each focused artist's signature
//! tags out. No database — `load.rs` maps the `card_art_tags` rows onto artwork indexes.
//!
//! **Every share is over *tagged* artworks.** Tagger coverage is incomplete (an untagged
//! artwork isn't "an artwork depicting nothing"), so both an artist's share and the catalog's
//! baseline count only artworks carrying at least one tag.
//!
//! **Broad vs specific.** The mapping is stored hierarchy-expanded (`squirrel` ⇒ `rodent` ⇒
//! `animal`), and the parent links aren't kept, so the raw counts are topped by ancestors.
//! Among the [`CANDIDATES`] most-used tags, a tag is **broad** when another candidate's
//! artworks are a subset of its own (strictly fewer, or the same set with a smaller ingest-time
//! `taggings_count`) — the shape an expanded ancestor always has. The rest are the common
//! **subjects**. Descendants outside the candidates aren't seen, so a "subject" can still have
//! rarer children; the wire says so.
//!
//! **Signature tags** — what an artist paints more than the catalog does: for an artist with
//! `n` tagged artworks, `c` of them carrying tag `t`, and `t` on a share `p` of the catalog's
//! tagged artworks, the lift is `(c / n) / p`. A tag qualifies at `c ≥ MIN_SUPPORT`, `n ≥
//! MIN_ARTIST_ARTWORKS` and lift `≥ MIN_LIFT`, and ranks by `c · ln(lift)` — the tag's
//! contribution to the artist's divergence from the catalog, so a strong-but-rare tag and a
//! frequent-but-mild one are weighed on one scale, and noise from tiny samples is floored out.
//! A broader tag covering exactly the same artworks of theirs as a stronger one already kept
//! adds nothing and is skipped (an expanded ancestor, typically).

use std::collections::HashMap;

use super::aggregate::Catalog;

/// The most-used tags the broad/specific split examines.
pub(super) const CANDIDATES: usize = 300;
/// Rows in `common` / `broad`.
pub(super) const COMMON_LIMIT: usize = 40;
pub(super) const BROAD_LIMIT: usize = 20;
/// Signature-tag floors (see the module docs).
pub(super) const MIN_ARTIST_ARTWORKS: u32 = 10;
pub(super) const MIN_SUPPORT: u32 = 3;
pub(super) const MIN_LIFT: f64 = 1.5;
/// Signature tags per artist.
pub(super) const SIGNATURE_LIMIT: usize = 5;

/// One tag and the listed artworks carrying it (indexes into [`Catalog::artworks`], sorted,
/// distinct).
#[derive(Debug, Clone)]
pub(super) struct TagMembers {
    pub slug: String,
    pub label: String,
    /// The ingest-time `art_tags.taggings_count` — only a tiebreak for equal sets.
    pub ingest_count: i32,
    pub artworks: Vec<u32>,
}

/// One tag's catalog count, as listed.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct TagCount {
    pub tag: usize,
    pub artworks: u32,
    pub share: f64,
    pub nested: u32,
}

/// One signature tag.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Signature {
    pub tag: usize,
    pub artworks: u32,
    pub share: f64,
    pub catalog_share: f64,
    pub lift: f64,
}

/// One artist's tag profile.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct ArtistTags {
    pub tagged_artworks: u32,
    /// `None` below [`MIN_ARTIST_ARTWORKS`].
    pub signature: Option<Vec<Signature>>,
}

/// The folded tag statistics.
#[derive(Debug, Clone)]
pub(super) struct TagStats {
    pub tags: Vec<TagMembers>,
    pub artworks: u32,
    pub tagged_artworks: u32,
    /// Tags with at least one listed artwork.
    pub used_tags: u32,
    pub common: Vec<TagCount>,
    pub broad: Vec<TagCount>,
    /// Per focused artist index.
    pub by_artist: HashMap<u32, ArtistTags>,
}

fn share(part: u32, whole: u32) -> f64 {
    if whole == 0 {
        0.0
    } else {
        f64::from(part) / f64::from(whole)
    }
}

/// A fixed-size bit set over artwork indexes.
struct Bits(Vec<u64>);

impl Bits {
    fn of(members: &[u32], len: usize) -> Self {
        let mut words = vec![0u64; len.div_ceil(64)];
        for &m in members {
            words[m as usize / 64] |= 1 << (m % 64);
        }
        Bits(words)
    }

    fn is_subset_of(&self, other: &Bits) -> bool {
        self.0.iter().zip(&other.0).all(|(a, b)| a & !b == 0)
    }
}

/// A well-mixed 64-bit value per artwork index, summed into an order-free set fingerprint.
fn mix(index: u32) -> u64 {
    let mut x = u64::from(index).wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// Fold the tags over the catalog, with signature tags for the `focus` artists.
pub(super) fn tag_stats(catalog: &Catalog, tags: Vec<TagMembers>, focus: &[u32]) -> TagStats {
    let len = catalog.artworks.len();
    let mut tagged = vec![false; len];
    for tag in &tags {
        for &artwork in &tag.artworks {
            tagged[artwork as usize] = true;
        }
    }
    let tagged_total = tagged.iter().filter(|t| **t).count() as u32;
    let count = |tag: &TagMembers| tag.artworks.len() as u32;

    // The most-used tags, most used first (ingest count, then slug, as tiebreaks).
    let mut used: Vec<usize> = (0..tags.len())
        .filter(|&t| !tags[t].artworks.is_empty())
        .collect();
    used.sort_by(|&a, &b| {
        count(&tags[b])
            .cmp(&count(&tags[a]))
            .then(tags[b].ingest_count.cmp(&tags[a].ingest_count))
            .then_with(|| tags[a].slug.cmp(&tags[b].slug))
    });
    let candidates: Vec<usize> = used.iter().copied().take(CANDIDATES).collect();
    let bits: Vec<Bits> = candidates
        .iter()
        .map(|&t| Bits::of(&tags[t].artworks, len))
        .collect();
    // `t` is broader than `s` when s ⊆ t and t is strictly bigger, or the same set with the
    // bigger ingest count (an expanded ancestor counts at least its children upstream).
    let broader = |t: usize, s: usize| {
        let (ct, cs) = (count(&tags[candidates[t]]), count(&tags[candidates[s]]));
        let bigger = ct > cs
            || (ct == cs && tags[candidates[t]].ingest_count > tags[candidates[s]].ingest_count);
        bigger && bits[s].is_subset_of(&bits[t])
    };
    let mut common = Vec::new();
    let mut broad = Vec::new();
    for t in 0..candidates.len() {
        let nested = (0..candidates.len())
            .filter(|&s| s != t && broader(t, s))
            .count() as u32;
        let row = TagCount {
            tag: candidates[t],
            artworks: count(&tags[candidates[t]]),
            share: share(count(&tags[candidates[t]]), tagged_total),
            nested,
        };
        if nested == 0 {
            if common.len() < COMMON_LIMIT {
                common.push(row);
            }
        } else if broad.len() < BROAD_LIMIT {
            broad.push(row);
        }
    }

    TagStats {
        by_artist: signatures(catalog, &tags, &tagged, tagged_total, focus),
        artworks: len as u32,
        tagged_artworks: tagged_total,
        used_tags: used.len() as u32,
        common,
        broad,
        tags,
    }
}

/// The focused artists' tag profiles (see the module docs for the measure).
fn signatures(
    catalog: &Catalog,
    tags: &[TagMembers],
    tagged: &[bool],
    tagged_total: u32,
    focus: &[u32],
) -> HashMap<u32, ArtistTags> {
    let mut focused: HashMap<u32, u32> = HashMap::new(); // artist → its tagged artworks
    for &artist in focus {
        let n = catalog.artists[artist as usize]
            .artworks
            .keys()
            .filter(|&&a| tagged[a as usize])
            .count() as u32;
        focused.insert(artist, n);
    }
    // (artist, tag) → (artworks, set fingerprint), for artists past the size floor only.
    let mut pairs: HashMap<(u32, usize), (u32, u64)> = HashMap::new();
    for (t, tag) in tags.iter().enumerate() {
        if (tag.artworks.len() as u32) < MIN_SUPPORT {
            continue;
        }
        for &artwork in &tag.artworks {
            for &artist in &catalog.artworks[artwork as usize].artists {
                if focused
                    .get(&artist)
                    .is_some_and(|&n| n >= MIN_ARTIST_ARTWORKS)
                {
                    let entry = pairs.entry((artist, t)).or_default();
                    entry.0 += 1;
                    entry.1 = entry.1.wrapping_add(mix(artwork));
                }
            }
        }
    }
    let mut by_artist: HashMap<u32, Vec<(usize, u32, u64)>> = HashMap::new();
    for ((artist, tag), (c, fingerprint)) in pairs {
        by_artist
            .entry(artist)
            .or_default()
            .push((tag, c, fingerprint));
    }

    focused
        .into_iter()
        .map(|(artist, n)| {
            if n < MIN_ARTIST_ARTWORKS {
                return (
                    artist,
                    ArtistTags {
                        tagged_artworks: n,
                        signature: None,
                    },
                );
            }
            let mut scored: Vec<(f64, Signature, u64)> = by_artist
                .remove(&artist)
                .unwrap_or_default()
                .into_iter()
                .filter(|&(_, c, _)| c >= MIN_SUPPORT)
                .filter_map(|(tag, c, fingerprint)| {
                    let mine = share(c, n);
                    let catalog_share = share(tags[tag].artworks.len() as u32, tagged_total);
                    let lift = mine / catalog_share;
                    (lift.is_finite() && lift >= MIN_LIFT).then(|| {
                        (
                            f64::from(c) * lift.ln(),
                            Signature {
                                tag,
                                artworks: c,
                                share: mine,
                                catalog_share,
                                lift,
                            },
                            fingerprint,
                        )
                    })
                })
                .collect();
            scored.sort_by(|a, b| {
                b.0.total_cmp(&a.0)
                    .then_with(|| tags[a.1.tag].slug.cmp(&tags[b.1.tag].slug))
            });
            let mut kept: Vec<Signature> = Vec::new();
            let mut seen: Vec<(u32, u64)> = Vec::new();
            for (_, signature, fingerprint) in scored {
                if kept.len() == SIGNATURE_LIMIT {
                    break;
                }
                let set = (signature.artworks, fingerprint);
                if seen.contains(&set) {
                    continue;
                }
                seen.push(set);
                kept.push(signature);
            }
            (
                artist,
                ArtistTags {
                    tagged_artworks: n,
                    signature: Some(kept),
                },
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::aggregate::tests::printing;
    use super::*;

    fn members(catalog: &Catalog, slug: &str, ingest: i32, artworks: &[&str]) -> TagMembers {
        let mut indexes: Vec<u32> = artworks.iter().map(|a| catalog.artwork_index[*a]).collect();
        indexes.sort_unstable();
        indexes.dedup();
        TagMembers {
            slug: slug.to_string(),
            label: slug.to_string(),
            ingest_count: ingest,
            artworks: indexes,
        }
    }

    fn slugs(stats: &TagStats, rows: &[TagCount]) -> Vec<String> {
        rows.iter()
            .map(|row| stats.tags[row.tag].slug.clone())
            .collect()
    }

    /// Twelve artworks by Ann (a1..a12) and twelve by Bo (b1..b12).
    fn two_artists() -> Catalog {
        let mut catalog = Catalog::default();
        let names: Vec<String> = (1..=12)
            .flat_map(|i| [format!("a{i}"), format!("b{i}")])
            .collect();
        for (id, art) in names.iter().enumerate() {
            let artist = if art.starts_with('a') { "Ann" } else { "Bo" };
            catalog.push(printing(
                id as i32,
                "x",
                Some(artist),
                Some(art),
                "2020-01-01",
            ));
        }
        catalog
    }

    fn arts(prefix: &str, range: std::ops::RangeInclusive<u32>) -> Vec<String> {
        range.map(|i| format!("{prefix}{i}")).collect()
    }

    fn refs(values: &[String]) -> Vec<&str> {
        values.iter().map(String::as_str).collect()
    }

    #[test]
    fn ancestors_are_set_aside_as_broad() {
        let catalog = two_artists();
        let squirrel = arts("a", 1..=3);
        let mut rodent = squirrel.clone();
        rodent.extend(arts("b", 1..=2));
        let mut animal = rodent.clone();
        animal.extend(arts("b", 3..=6));
        let tags = vec![
            members(&catalog, "squirrel", 10, &refs(&squirrel)),
            members(&catalog, "rodent", 20, &refs(&rodent)),
            members(&catalog, "animal", 90, &refs(&animal)),
            members(&catalog, "forest", 40, &refs(&arts("a", 4..=7))),
            members(&catalog, "unused", 5, &[]),
        ];
        let stats = tag_stats(&catalog, tags, &[]);
        assert_eq!(stats.artworks, 24);
        // Tagged: a1..a7 and b1..b6.
        assert_eq!(stats.tagged_artworks, 13);
        assert_eq!(stats.used_tags, 4);
        assert_eq!(slugs(&stats, &stats.common), ["forest", "squirrel"]);
        assert_eq!(slugs(&stats, &stats.broad), ["animal", "rodent"]);
        assert_eq!(stats.broad[0].nested, 2, "animal holds rodent and squirrel");
        assert_eq!(stats.broad[1].nested, 1);
        assert_eq!(stats.common[0].artworks, 4);
        assert!((stats.common[0].share - 4.0 / 13.0).abs() < 1e-9);
    }

    #[test]
    fn an_equal_set_is_broad_only_by_its_bigger_ingest_count() {
        let catalog = two_artists();
        let same = arts("a", 1..=2);
        let tags = vec![
            members(&catalog, "relic", 14, &refs(&same)),
            members(&catalog, "object", 9_517, &refs(&same)),
            members(&catalog, "twin", 14, &refs(&arts("b", 1..=2))),
            members(&catalog, "twin-too", 14, &refs(&arts("b", 1..=2))),
        ];
        let stats = tag_stats(&catalog, tags, &[]);
        assert_eq!(slugs(&stats, &stats.broad), ["object"]);
        // Same set and same ingest count: neither is the other's ancestor.
        assert_eq!(slugs(&stats, &stats.common), ["relic", "twin", "twin-too"]);
    }

    #[test]
    fn signature_tags_measure_lift_over_tagged_artworks_with_floors() {
        let catalog = two_artists();
        let ann = catalog
            .artists
            .iter()
            .position(|a| a.name == "Ann")
            .unwrap() as u32;
        let bo = catalog.artists.iter().position(|a| a.name == "Bo").unwrap() as u32;
        // Every artwork tagged `person`; Ann paints forests (8 of hers, 1 of Bo's), Bo
        // storms; `rare-thing` sits on 2 of Ann's — under the support floor.
        let everyone: Vec<String> = arts("a", 1..=12)
            .into_iter()
            .chain(arts("b", 1..=12))
            .collect();
        let mut forest = arts("a", 1..=8);
        forest.push("b1".into());
        let tags = vec![
            members(&catalog, "person", 50, &refs(&everyone)),
            members(&catalog, "forest", 40, &refs(&forest)),
            members(&catalog, "storm", 30, &refs(&arts("b", 1..=6))),
            members(&catalog, "rare-thing", 2, &refs(&arts("a", 1..=2))),
        ];
        let stats = tag_stats(&catalog, tags, &[ann, bo]);
        let profile = &stats.by_artist[&ann];
        assert_eq!(profile.tagged_artworks, 12);
        let signature = profile.signature.as_ref().unwrap();
        // `person` has lift 1 (not over-represented), `rare-thing` lacks support.
        assert_eq!(signature.len(), 1, "{signature:?}");
        let forest = &signature[0];
        assert_eq!(stats.tags[forest.tag].slug, "forest");
        assert_eq!(forest.artworks, 8);
        assert!((forest.share - 8.0 / 12.0).abs() < 1e-9);
        assert!((forest.catalog_share - 9.0 / 24.0).abs() < 1e-9);
        assert!((forest.lift - (8.0 / 12.0) / (9.0 / 24.0)).abs() < 1e-9);

        let bo_signature = stats.by_artist[&bo].signature.as_ref().unwrap();
        assert_eq!(
            bo_signature
                .iter()
                .map(|s| stats.tags[s.tag].slug.as_str())
                .collect::<Vec<_>>(),
            ["storm"]
        );
    }

    #[test]
    fn a_small_body_of_tagged_work_gets_no_signature_and_an_identical_ancestor_is_skipped() {
        let mut catalog = two_artists();
        // Cy: three artworks — under the artist floor.
        for i in 1..=3 {
            catalog.push(printing(
                100 + i,
                "c",
                Some("Cy"),
                Some(&format!("c{i}")),
                "2020-01-01",
            ));
        }
        let cy = catalog.artists.iter().position(|a| a.name == "Cy").unwrap() as u32;
        let ann = catalog
            .artists
            .iter()
            .position(|a| a.name == "Ann")
            .unwrap() as u32;
        let squirrel = arts("a", 1..=5);
        let mut rodent = squirrel.clone();
        rodent.push("b1".into()); // broader in the catalog, the same five of Ann's
        let tags = vec![
            members(&catalog, "squirrel", 5, &refs(&squirrel)),
            members(&catalog, "rodent", 9, &refs(&rodent)),
            members(
                &catalog,
                "filler",
                1,
                &refs(&[arts("a", 6..=12), arts("b", 2..=12)].concat()),
            ),
            members(&catalog, "cy-thing", 1, &["c1", "c2", "c3"]),
        ];
        let stats = tag_stats(&catalog, tags, &[ann, cy]);
        assert_eq!(
            stats.by_artist[&cy],
            ArtistTags {
                tagged_artworks: 3,
                signature: None
            }
        );
        let signature = stats.by_artist[&ann].signature.as_ref().unwrap();
        assert_eq!(
            signature
                .iter()
                .map(|s| stats.tags[s.tag].slug.as_str())
                .collect::<Vec<_>>(),
            ["squirrel"],
            "rodent covers the same artworks of Ann's and adds nothing"
        );
    }

    #[test]
    fn no_tagged_artworks_is_well_formed() {
        let catalog = two_artists();
        let stats = tag_stats(&catalog, Vec::new(), &[0]);
        assert_eq!(stats.tagged_artworks, 0);
        assert!(stats.common.is_empty() && stats.broad.is_empty());
        assert_eq!(stats.by_artist[&0].signature, None);
    }
}
