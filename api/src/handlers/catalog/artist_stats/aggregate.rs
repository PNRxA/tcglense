//! The pure artist fold: listed printings in, per-artist and per-artwork tallies out. No
//! database, no clock — `load.rs` feeds it one printing at a time in id order, and everything
//! here is unit-tested on hand-built rows.
//!
//! **Multi-artist credits are split, and each co-artist is credited with the whole printing.**
//! Scryfall stores a co-credit as one display string (`"Jesper Ejsing & Kev Walker"`) beside a
//! list of artist ids (`cards.artist_ids`, comma-joined). The two can't be paired reliably — the
//! ids are opaque, a name-less id or an id-less name occurs, and the order isn't guaranteed to
//! match — so the artist is keyed by **name**: the credit is split on ` & ` (and ` // `, the
//! face separator a multi-face credit could carry), each part trimmed, and the parts folded
//! case-insensitively (whitespace collapsed), the first spelling seen being the one shown. A
//! printing credited to two artists therefore counts once for each of them, and the
//! per-artist counts sum to more than the credited printings; the leaderboard's totals say how
//! many printings were co-credited.
//!
//! **The id count only decides whether ` & ` may split** ([`split_credit`]): one artist's name
//! can itself hold an ampersand (`"Greg & Tim Hildebrandt"` is one credited artist, one id), so
//! a credit carrying **exactly one** artist id is never split on ` & ` — it is one artist and
//! not a multi-artist printing. Two or more ids, or none recorded (absent or empty), split as
//! above. ` // ` (the face separator) splits whatever the ids say; the faces of a one-artist
//! card fold back together as repeats.
//!
//! An **artwork** is an `illustration_id`: a reprint of the same painting adds a printing but
//! not an artwork. A printing without one still counts as a printing (and its date in the
//! artist's active years), but towards no artwork.
//!
//! **A double-sided printing's artwork is its front face's, and the front artist's alone**
//! ([`front_face_artwork`]). On the layouts where each face is its own painting (`transform`,
//! `modal_dfc`, `reversible_card`, `double_faced_token`, `art_series`) Scryfall carries no
//! top-level `illustration_id` — only one per face — and its top-level `artist` is the faces'
//! artists joined with ` & ` in face order, deduplicated (`"Nana Qi & GodMachine"`, one id per
//! face artist). `scryfall::map::map_card` stores that top-level credit and the
//! `illustration_id` of the first face that **has** one (`face_stat`; the stored `card_faces`
//! JSON keeps neither per-face field). So
//! the stored artwork is credited to the credit's first artist only; a back-face artist is
//! still credited with the printing (and its date) — their painting is on it — but with no
//! artwork from it. Every other layout's one artwork covers the whole card face (a split
//! card's halves share one upstream `illustration_id`), so all its co-artists are credited.
//!
//! What the stored columns can't say, left as is: a **back face's** painting is never an
//! artwork (its `illustration_id` isn't stored), so a back-face artist's `illustrations`, top
//! artwork and signature tags miss it — even when both faces share one artist; and the
//! front-face rule assumes Scryfall's face-order join with one artist per face (a face itself
//! co-credited, an uncredited front face, or a front face with no `illustration_id` — whose
//! printing would store the back face's artwork and hand it to the front artist — would
//! shift the attribution; none exists upstream as of 2026-12).

use std::collections::HashMap;

use chrono::{Datelike, NaiveDate};

/// The separator a credit string joins co-artists with.
const CO_ARTIST_SEPARATOR: &str = " & ";
/// The separator a multi-face credit joins its faces' credits with.
const FACE_SEPARATOR: &str = " // ";

/// The credit split into its artists, in order, without blanks or (case-insensitive)
/// repeats. `artist_ids` is how many artist ids the printing records (`cards.artist_ids`,
/// `0` when absent or empty): with exactly one, the credit names one artist, so ` & ` is part
/// of that name and only the face separator splits.
pub(super) fn split_credit(credit: &str, artist_ids: usize) -> Vec<&str> {
    let separators: &[&str] = if artist_ids == 1 {
        &[FACE_SEPARATOR]
    } else {
        &[CO_ARTIST_SEPARATOR, FACE_SEPARATOR]
    };
    let mut parts: Vec<&str> = vec![credit];
    for separator in separators {
        parts = parts
            .into_iter()
            .flat_map(|part| part.split(separator))
            .collect();
    }
    let mut seen: Vec<String> = Vec::new();
    let mut names = Vec::new();
    for part in parts.into_iter().map(str::trim).filter(|p| !p.is_empty()) {
        let key = artist_key(part);
        if !seen.contains(&key) {
            seen.push(key);
            names.push(part);
        }
    }
    names
}

/// The double-sided layouts: each face is its own painting, and Scryfall gives the printing
/// no top-level `illustration_id` (only `card_faces[].illustration_id`), so
/// `scryfall::map::map_card` stores the first face's that has one (the front face's). Every multi-artist printing of these
/// layouts upstream has no top-level artwork; every other layout (`split`, `adventure`,
/// `flip`, `meld`, single-faced) has one top-level artwork covering the whole card face.
const FRONT_FACE_ARTWORK_LAYOUTS: &[&str] = &[
    "transform",
    "modal_dfc",
    "reversible_card",
    "double_faced_token",
    "art_series",
];

/// Whether a printing of this `layout` stores the front face's artwork only
/// ([`FRONT_FACE_ARTWORK_LAYOUTS`]) — so of its credited artists only the first (the front
/// face's: Scryfall joins the faces' artists in face order) painted the stored artwork.
pub(super) fn front_face_artwork(layout: Option<&str>) -> bool {
    layout.is_some_and(|layout| FRONT_FACE_ARTWORK_LAYOUTS.contains(&layout))
}

/// How many artist ids a stored `cards.artist_ids` value lists (comma-joined; blanks skipped).
pub(super) fn artist_id_count(artist_ids: Option<&str>) -> usize {
    artist_ids.map_or(0, |ids| {
        ids.split(',').filter(|id| !id.trim().is_empty()).count()
    })
}

/// The credit of the one picture that stands for a printing (its art crop): the whole credit, or
/// the front face's artist alone where each face is its own painting ([`front_face_artwork`]).
pub(crate) fn printed_art_credit<'a>(
    layout: Option<&str>,
    credit: Option<&'a str>,
    artist_ids: Option<&str>,
) -> Option<&'a str> {
    let credit = credit?;
    if front_face_artwork(layout) {
        split_credit(credit, artist_id_count(artist_ids))
            .first()
            .copied()
    } else {
        Some(credit)
    }
}

/// The key an artist folds under: lowercased, inner whitespace collapsed.
pub(super) fn artist_key(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// One listed printing, as the fold reads it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Printing<'a> {
    pub id: i32,
    pub name: &'a str,
    pub artist: Option<&'a str>,
    /// How many artist ids the printing records ([`artist_id_count`]; `0` = none).
    pub artist_ids: usize,
    pub illustration: Option<&'a str>,
    /// The printing's release date, else its set's.
    pub released: Option<NaiveDate>,
    /// Scryfall's `layout` (`cards.layout`): whether `illustration` is the front face's
    /// alone ([`front_face_artwork`]).
    pub layout: Option<&'a str>,
}

/// The printing an artwork is shown through: the earliest dated (undated last), then the
/// lowest id.
#[derive(Debug, Clone)]
pub(super) struct Representative {
    pub released: Option<NaiveDate>,
    pub id: i32,
    pub name: String,
}

impl Representative {
    fn precedes(&self, released: Option<NaiveDate>, id: i32) -> bool {
        let rank = |date: Option<NaiveDate>| (date.is_none(), date);
        (rank(self.released), self.id) <= (rank(released), id)
    }
}

/// One artwork's tallies.
#[derive(Debug, Clone)]
pub(super) struct Artwork {
    pub illustration_id: String,
    pub printings: u32,
    pub representative: Representative,
    /// The artists credited on any of its printings (indexes into [`Catalog::artists`]).
    pub artists: Vec<u32>,
}

/// One artist's tallies.
#[derive(Debug, Clone)]
pub(super) struct Artist {
    pub name: String,
    pub printings: u32,
    pub first: Option<NaiveDate>,
    pub last: Option<NaiveDate>,
    /// Their printings per artwork (artwork index → count).
    pub artworks: HashMap<u32, u32>,
}

impl Artist {
    pub(super) fn illustrations(&self) -> u32 {
        self.artworks.len() as u32
    }

    /// The artwork they had printed most, with its count: ties go to the earlier-shown
    /// artwork, then the lower illustration id.
    pub(super) fn top_artwork(&self, artworks: &[Artwork]) -> Option<(u32, u32)> {
        self.artworks
            .iter()
            .map(|(&index, &count)| (index, count))
            .min_by(|&(a, a_count), &(b, b_count)| {
                let (ra, rb) = (&artworks[a as usize], &artworks[b as usize]);
                b_count
                    .cmp(&a_count)
                    .then_with(|| {
                        if ra
                            .representative
                            .precedes(rb.representative.released, rb.representative.id)
                        {
                            std::cmp::Ordering::Less
                        } else {
                            std::cmp::Ordering::Greater
                        }
                    })
                    .then_with(|| ra.illustration_id.cmp(&rb.illustration_id))
            })
    }
}

/// The folded catalog.
#[derive(Debug, Default)]
pub(super) struct Catalog {
    pub artists: Vec<Artist>,
    pub artworks: Vec<Artwork>,
    /// `illustration_id` → index into `artworks` (the tag load maps its rows through it).
    pub artwork_index: HashMap<String, u32>,
    pub printings: u32,
    pub credited_printings: u32,
    pub multi_artist_printings: u32,
    artist_index: HashMap<String, u32>,
}

impl Catalog {
    /// Fold one printing in.
    pub(super) fn push(&mut self, printing: Printing<'_>) {
        self.printings += 1;
        let artwork = printing.illustration.map(|id| self.artwork(id, printing));
        let names = printing
            .artist
            .map(|credit| split_credit(credit, printing.artist_ids))
            .unwrap_or_default();
        if names.is_empty() {
            return;
        }
        self.credited_printings += 1;
        if names.len() > 1 {
            self.multi_artist_printings += 1;
        }
        // On a double-sided printing the stored artwork is the front face's: it is the first
        // credited artist's alone, and the rest (the back face's) keep the printing only.
        let front_face_only = front_face_artwork(printing.layout);
        for (position, name) in names.into_iter().enumerate() {
            let index = self.artist(name);
            let artist = &mut self.artists[index as usize];
            artist.printings += 1;
            if let Some(date) = printing.released {
                artist.first = Some(artist.first.map_or(date, |d| d.min(date)));
                artist.last = Some(artist.last.map_or(date, |d| d.max(date)));
            }
            if let Some(artwork) = artwork.filter(|_| position == 0 || !front_face_only) {
                *artist.artworks.entry(artwork).or_default() += 1;
                let credited = &mut self.artworks[artwork as usize].artists;
                if !credited.contains(&index) {
                    credited.push(index);
                }
            }
        }
    }

    /// The artwork's index, creating it — and counting this printing towards it.
    fn artwork(&mut self, illustration_id: &str, printing: Printing<'_>) -> u32 {
        let index = match self.artwork_index.get(illustration_id) {
            Some(&index) => index,
            None => {
                let index = self.artworks.len() as u32;
                self.artwork_index
                    .insert(illustration_id.to_string(), index);
                self.artworks.push(Artwork {
                    illustration_id: illustration_id.to_string(),
                    printings: 0,
                    representative: Representative {
                        released: printing.released,
                        id: printing.id,
                        name: printing.name.to_string(),
                    },
                    artists: Vec::new(),
                });
                index
            }
        };
        let artwork = &mut self.artworks[index as usize];
        artwork.printings += 1;
        if !artwork
            .representative
            .precedes(printing.released, printing.id)
        {
            artwork.representative = Representative {
                released: printing.released,
                id: printing.id,
                name: printing.name.to_string(),
            };
        }
        index
    }

    fn artist(&mut self, name: &str) -> u32 {
        let key = artist_key(name);
        if let Some(&index) = self.artist_index.get(&key) {
            return index;
        }
        let index = self.artists.len() as u32;
        self.artist_index.insert(key, index);
        self.artists.push(Artist {
            name: name.to_string(),
            printings: 0,
            first: None,
            last: None,
            artworks: HashMap::new(),
        });
        index
    }

    /// The artists in leaderboard order for `sort`, at most `limit`: the measure, then the
    /// other measure, then the name (case-insensitively) — a total order, so the cut is
    /// deterministic.
    pub(super) fn ranked(&self, sort: ArtistSort, limit: usize) -> Vec<u32> {
        let mut order: Vec<u32> = (0..self.artists.len() as u32).collect();
        let key = |index: &u32| {
            let artist = &self.artists[*index as usize];
            let (first, second) = match sort {
                ArtistSort::Printings => (artist.printings, artist.illustrations()),
                ArtistSort::Illustrations => (artist.illustrations(), artist.printings),
            };
            (
                std::cmp::Reverse(first),
                std::cmp::Reverse(second),
                artist_key(&artist.name),
            )
        };
        order.sort_by_cached_key(key);
        order.truncate(limit);
        order
    }
}

/// A release date's year.
pub(super) fn year(date: Option<NaiveDate>) -> Option<i32> {
    date.map(|d| d.year())
}

/// The leaderboard orderings (a closed set: the memo key and the `?sort=` values).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ArtistSort {
    Printings,
    Illustrations,
}

impl ArtistSort {
    pub(super) const ALL: [ArtistSort; 2] = [ArtistSort::Printings, ArtistSort::Illustrations];

    pub(super) fn token(self) -> &'static str {
        match self {
            ArtistSort::Printings => "printings",
            ArtistSort::Illustrations => "illustrations",
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub(in super::super) fn date(value: &str) -> Option<NaiveDate> {
        NaiveDate::parse_from_str(value, "%Y-%m-%d").ok()
    }

    pub(in super::super) fn printing<'a>(
        id: i32,
        name: &'a str,
        artist: Option<&'a str>,
        illustration: Option<&'a str>,
        released: &str,
    ) -> Printing<'a> {
        Printing {
            id,
            name,
            artist,
            artist_ids: 0,
            illustration,
            released: date(released),
            layout: None,
        }
    }

    fn artist<'c>(catalog: &'c Catalog, name: &str) -> &'c Artist {
        catalog
            .artists
            .iter()
            .find(|a| a.name == name)
            .unwrap_or_else(|| panic!("no artist {name}"))
    }

    #[test]
    fn a_credit_splits_into_its_artists() {
        assert_eq!(split_credit("Rebecca Guay", 1), vec!["Rebecca Guay"]);
        assert_eq!(
            split_credit("Jesper Ejsing & Kev Walker", 2),
            vec!["Jesper Ejsing", "Kev Walker"]
        );
        assert_eq!(split_credit("A // B & C", 0), vec!["A", "B", "C"]);
        // Repeats (a two-face credit naming one artist twice) and blanks fold away.
        assert_eq!(
            split_credit("Nils Hamm // nils  hamm", 1),
            vec!["Nils Hamm"]
        );
        assert!(split_credit("  ", 0).is_empty());
        // An ampersand inside a name (no surrounding spaces) is not a separator.
        assert_eq!(split_credit("Tom&Jerry", 0), vec!["Tom&Jerry"]);
    }

    #[test]
    fn the_printed_art_is_the_front_artists_only_where_faces_differ() {
        let both = Some("Nana Qi & GodMachine");
        let two = Some("a,b");
        for layout in FRONT_FACE_ARTWORK_LAYOUTS {
            let credit = printed_art_credit(Some(layout), both, two);
            assert_eq!(credit, Some("Nana Qi"), "{layout}");
        }
        // One picture the two of them painted, or halves of one: both.
        for layout in [None, Some("normal"), Some("split"), Some("adventure")] {
            assert_eq!(printed_art_credit(layout, both, two), both, "{layout:?}");
        }
        // One artist whose name holds an ampersand.
        let pair = Some("Greg & Tim Hildebrandt");
        assert_eq!(printed_art_credit(Some("transform"), pair, Some("a")), pair);
        assert_eq!(printed_art_credit(Some("transform"), None, None), None);
        assert_eq!(printed_art_credit(Some("transform"), Some(" "), None), None);
    }

    #[test]
    fn the_artist_id_count_decides_whether_an_ampersand_splits() {
        // One id: one artist whose name holds ` & ` — kept whole.
        assert_eq!(
            split_credit("Greg & Tim Hildebrandt", 1),
            vec!["Greg & Tim Hildebrandt"]
        );
        // Two (or more) ids: a co-credit.
        assert_eq!(
            split_credit("Greg & Tim Hildebrandt", 2),
            vec!["Greg", "Tim Hildebrandt"]
        );
        // No ids recorded: the name-based split.
        assert_eq!(
            split_credit("Greg & Tim Hildebrandt", 0),
            vec!["Greg", "Tim Hildebrandt"]
        );
        // One id still folds a multi-face credit's faces.
        assert_eq!(
            split_credit("Greg & Tim Hildebrandt // Greg & Tim Hildebrandt", 1),
            vec!["Greg & Tim Hildebrandt"]
        );

        assert_eq!(artist_id_count(None), 0);
        assert_eq!(artist_id_count(Some("")), 0);
        assert_eq!(artist_id_count(Some("a")), 1);
        assert_eq!(artist_id_count(Some("a,b")), 2);
        assert_eq!(artist_id_count(Some("a,,")), 1);
    }

    #[test]
    fn a_one_id_credit_is_one_artist_and_not_multi_artist() {
        let mut catalog = Catalog::default();
        catalog.push(Printing {
            artist_ids: 1,
            ..printing(
                1,
                "Shivan Dragon",
                Some("Greg & Tim Hildebrandt"),
                Some("art-1"),
                "2000-01-01",
            )
        });
        catalog.push(Printing {
            artist_ids: 2,
            ..printing(2, "Duo", Some("Ann & Bo"), Some("art-2"), "2000-01-01")
        });
        assert_eq!(catalog.credited_printings, 2);
        assert_eq!(catalog.multi_artist_printings, 1);
        let names: Vec<&str> = catalog.artists.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Greg & Tim Hildebrandt", "Ann", "Bo"]);
        assert_eq!(artist(&catalog, "Greg & Tim Hildebrandt").printings, 1);
    }

    #[test]
    fn co_artists_are_each_credited_with_the_whole_printing() {
        let mut catalog = Catalog::default();
        catalog.push(printing(
            1,
            "Duo",
            Some("Ann & Bo"),
            Some("art-1"),
            "2020-01-01",
        ));
        catalog.push(printing(
            2,
            "Solo",
            Some("Ann"),
            Some("art-2"),
            "2021-01-01",
        ));
        catalog.push(printing(3, "Blank", None, Some("art-3"), "2021-01-01"));

        assert_eq!(catalog.printings, 3);
        assert_eq!(catalog.credited_printings, 2);
        assert_eq!(catalog.multi_artist_printings, 1);
        assert_eq!(catalog.artists.len(), 2);
        assert_eq!(artist(&catalog, "Ann").printings, 2);
        assert_eq!(artist(&catalog, "Bo").printings, 1);
        assert_eq!(artist(&catalog, "Bo").illustrations(), 1);
        // The shared artwork lists both artists; the uncredited one none.
        let art1 = catalog.artwork_index["art-1"] as usize;
        assert_eq!(catalog.artworks[art1].artists.len(), 2);
        assert!(
            catalog.artworks[catalog.artwork_index["art-3"] as usize]
                .artists
                .is_empty()
        );
    }

    #[test]
    fn names_fold_case_insensitively_keeping_the_first_spelling() {
        let mut catalog = Catalog::default();
        catalog.push(printing(1, "A", Some("Kev Walker"), None, "2001-01-01"));
        catalog.push(printing(2, "B", Some("kev  walker"), None, "2002-01-01"));
        assert_eq!(catalog.artists.len(), 1);
        assert_eq!(catalog.artists[0].name, "Kev Walker");
        assert_eq!(catalog.artists[0].printings, 2);
        // No artwork ids: printings without artworks.
        assert_eq!(catalog.artists[0].illustrations(), 0);
        assert!(catalog.artists[0].top_artwork(&catalog.artworks).is_none());
    }

    #[test]
    fn a_reprint_of_the_same_painting_is_one_illustration() {
        let mut catalog = Catalog::default();
        catalog.push(printing(5, "Bolt", Some("Ann"), Some("bolt"), "2010-01-01"));
        catalog.push(printing(3, "Bolt", Some("Ann"), Some("bolt"), "1994-01-01"));
        catalog.push(printing(9, "Bolt", Some("Ann"), Some("bolt"), "2020-01-01"));
        catalog.push(printing(
            7,
            "Giant",
            Some("Ann"),
            Some("giant"),
            "2015-01-01",
        ));
        let ann = artist(&catalog, "Ann");
        assert_eq!(ann.printings, 4);
        assert_eq!(ann.illustrations(), 2);
        assert_eq!(year(ann.first), Some(1994));
        assert_eq!(year(ann.last), Some(2020));

        let (index, count) = ann.top_artwork(&catalog.artworks).unwrap();
        let top = &catalog.artworks[index as usize];
        assert_eq!((top.illustration_id.as_str(), count), ("bolt", 3));
        // Shown through its earliest printing, whatever order the rows came in.
        assert_eq!(top.representative.id, 3);
    }

    #[test]
    fn undated_printings_count_but_never_set_the_years() {
        let mut catalog = Catalog::default();
        catalog.push(printing(1, "A", Some("Ann"), Some("x"), "garbage"));
        catalog.push(printing(2, "A", Some("Ann"), Some("x"), "2003-05-05"));
        let ann = artist(&catalog, "Ann");
        assert_eq!(ann.printings, 2);
        assert_eq!((year(ann.first), year(ann.last)), (Some(2003), Some(2003)));
        // The dated printing represents the artwork, ahead of the undated one.
        assert_eq!(catalog.artworks[0].representative.id, 2);
    }

    #[test]
    fn the_leaderboard_orders_by_the_measure_then_the_other_then_the_name() {
        let mut catalog = Catalog::default();
        // Ann: 3 printings of 1 artwork; Bo: 2 printings of 2; Cy: 2 printings of 2.
        for id in 1..=3 {
            catalog.push(printing(id, "x", Some("Ann"), Some("a1"), "2000-01-01"));
        }
        catalog.push(printing(4, "y", Some("cy"), Some("c1"), "2000-01-01"));
        catalog.push(printing(5, "y", Some("cy"), Some("c2"), "2000-01-01"));
        catalog.push(printing(6, "z", Some("Bo"), Some("b1"), "2000-01-01"));
        catalog.push(printing(7, "z", Some("Bo"), Some("b2"), "2000-01-01"));
        let names = |order: Vec<u32>| -> Vec<String> {
            order
                .into_iter()
                .map(|i| catalog.artists[i as usize].name.clone())
                .collect()
        };
        assert_eq!(
            names(catalog.ranked(ArtistSort::Printings, 10)),
            ["Ann", "Bo", "cy"]
        );
        assert_eq!(
            names(catalog.ranked(ArtistSort::Illustrations, 10)),
            ["Bo", "cy", "Ann"]
        );
        assert_eq!(names(catalog.ranked(ArtistSort::Illustrations, 1)), ["Bo"]);
    }

    /// A double-sided printing whose faces have different painters, exactly as Scryfall ships
    /// one (Archangel Avacyn // Avacyn, the Purifier, `transform`): the top-level credit is
    /// the faces' artists joined in face order (`"Nana Qi & GodMachine"`, two ids), there is
    /// no top-level `illustration_id`, and `map_card` stores the front face's. The front
    /// painting is the front artist's alone; the back artist keeps the printing.
    #[test]
    fn a_double_sided_printings_front_artwork_is_the_front_artists_alone() {
        let mut catalog = Catalog::default();
        catalog.push(Printing {
            artist_ids: 2,
            layout: Some("transform"),
            ..printing(
                1,
                "Archangel Avacyn // Avacyn, the Purifier",
                Some("Nana Qi & GodMachine"),
                Some("front-art"),
                "2016-04-08",
            )
        });
        // GodMachine's own (single-faced) painting.
        catalog.push(printing(
            2,
            "Solo",
            Some("GodMachine"),
            Some("god-art"),
            "2017-01-01",
        ));

        assert_eq!(catalog.multi_artist_printings, 1, "two credited artists");
        let front = catalog.artwork_index["front-art"] as usize;
        let credited: Vec<&str> = catalog.artworks[front]
            .artists
            .iter()
            .map(|&i| catalog.artists[i as usize].name.as_str())
            .collect();
        assert_eq!(credited, ["Nana Qi"], "the back artist didn't paint it");

        let nana = artist(&catalog, "Nana Qi");
        assert_eq!((nana.printings, nana.illustrations()), (1, 1));
        let god = artist(&catalog, "GodMachine");
        assert_eq!(god.printings, 2, "the back face is on the printing");
        assert_eq!(god.illustrations(), 1, "only their own painting");
        assert_eq!(year(god.first), Some(2016));
        let (top, count) = god.top_artwork(&catalog.artworks).unwrap();
        assert_eq!(
            (
                catalog.artworks[top as usize].illustration_id.as_str(),
                count
            ),
            ("god-art", 1)
        );
        // Every double-sided layout Scryfall gives no top-level artwork reads the same way.
        for layout in [
            "modal_dfc",
            "reversible_card",
            "double_faced_token",
            "art_series",
        ] {
            let mut catalog = Catalog::default();
            catalog.push(Printing {
                artist_ids: 2,
                layout: Some(layout),
                ..printing(1, "x", Some("Ann & Bo"), Some("a"), "2020-01-01")
            });
            assert_eq!(artist(&catalog, "Bo").illustrations(), 0, "{layout}");
            assert_eq!(artist(&catalog, "Bo").printings, 1, "{layout}");
        }
    }

    /// One image, one `illustration_id` for the whole card (a split card's two halves, an
    /// adventure, a flip card, any single-faced co-painting): every credited artist painted
    /// it, so every one is credited with the artwork.
    #[test]
    fn a_single_image_co_credit_credits_the_artwork_to_every_artist() {
        for layout in [None, Some("normal"), Some("split"), Some("adventure")] {
            let mut catalog = Catalog::default();
            // Fire // Ice: "David Martin & Franz Vohwinkel", two ids, one top-level artwork.
            catalog.push(Printing {
                artist_ids: 2,
                layout,
                ..printing(
                    1,
                    "Fire // Ice",
                    Some("David Martin & Franz Vohwinkel"),
                    Some("fire-ice"),
                    "2001-06-04",
                )
            });
            assert_eq!(catalog.artworks[0].artists.len(), 2, "{layout:?}");
            assert_eq!(
                artist(&catalog, "Franz Vohwinkel").illustrations(),
                1,
                "{layout:?}"
            );
        }
    }

    #[test]
    fn only_the_layouts_without_a_top_level_artwork_take_the_front_faces() {
        for layout in [
            "transform",
            "modal_dfc",
            "reversible_card",
            "double_faced_token",
            "art_series",
        ] {
            assert!(front_face_artwork(Some(layout)), "{layout}");
        }
        for layout in ["normal", "split", "flip", "adventure", "meld", "saga", ""] {
            assert!(!front_face_artwork(Some(layout)), "{layout}");
        }
        assert!(!front_face_artwork(None));
    }
}
