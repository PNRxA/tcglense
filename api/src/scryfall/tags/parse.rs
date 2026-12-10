//! Streaming parse of a Tagger bulk file (`art_tags` / `oracle_tags`) into the expansion's
//! [`TagInput`]s. One tag per line — bare in the JSONL files, or comma-terminated inside
//! array brackets in the legacy JSON ones, same shape as the card and rulings files (a
//! single tag line can run to ~1MB; the reader's line buffer grows as needed).

use std::collections::HashSet;

use reqwest::Client;

use super::super::client;
use super::super::ingest::IngestError;
use super::super::model::ScryfallTag;
use super::expand::TagInput;
use super::kind::TagKind;

/// Stream the bulk file at `url` and parse each line as a `K` tag.
pub(super) async fn collect_tags<K: TagKind>(
    client: &Client,
    url: &str,
) -> Result<Vec<TagInput>, IngestError> {
    let stream = client::download_stream(client, url).await?;
    let mut lines = client::json_lines(stream).await?;

    let mut inputs: Vec<TagInput> = Vec::new();
    let mut seen_slugs: HashSet<String> = HashSet::new();
    let mut skipped_parse: u64 = 0;
    while let Some(raw) = lines.next_line().await? {
        match parse_tag_line::<K>(&raw, &mut seen_slugs) {
            Ok(Some(input)) => inputs.push(input),
            Ok(None) => {}
            Err(err) => {
                skipped_parse += 1;
                if skipped_parse <= 5 {
                    tracing::warn!(error = %err, "skipping unparseable {} line", K::NOUN);
                }
            }
        }
    }
    if skipped_parse > 0 {
        tracing::warn!(
            count = skipped_parse,
            "skipped unparseable {} lines",
            K::NOUN
        );
    }
    Ok(inputs)
}

/// Parse one bulk-file line into a [`TagInput`]. `Ok(None)` = structurally fine but
/// nothing to keep (array bracket, blank, a foreign tag type, a slugless or duplicate
/// tag); `Err` = a malformed JSON line, counted and skipped by the caller.
pub(super) fn parse_tag_line<K: TagKind>(
    raw: &str,
    seen_slugs: &mut HashSet<String>,
) -> Result<Option<TagInput>, serde_json::Error> {
    let line = raw.trim();
    let line = line.strip_suffix(',').unwrap_or(line).trim();
    if line.is_empty() || line == "[" || line == "]" {
        return Ok(None);
    }
    let tag: ScryfallTag = serde_json::from_str(line)?;
    // Keep only complete tags of this kind (a `slug`, and no foreign tag type — each kind
    // ships in its own file). The file's slugs are canonical-unique; a duplicate would
    // break the swap's unique index, so drop repeats defensively.
    let Some(slug) = tag.slug.filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if tag.kind.as_deref().is_some_and(|k| k != K::LINE_TYPE) {
        return Ok(None);
    }
    if !seen_slugs.insert(slug.clone()) {
        tracing::warn!(slug = %slug, "skipping duplicate {} slug", K::NOUN);
        return Ok(None);
    }
    Ok(Some(TagInput {
        scryfall_id: tag.id,
        label: tag.label.unwrap_or_else(|| slug.clone()),
        slug,
        description: tag.description.filter(|d| !d.is_empty()),
        child_ids: tag.child_ids.unwrap_or_default(),
        taggings: tag
            .taggings
            .unwrap_or_default()
            .into_iter()
            .filter_map(K::tagging_target)
            .collect(),
    }))
}

#[cfg(test)]
mod tests {
    use super::super::kind::{ArtTags, OracleTags};
    use super::*;

    /// A verbatim line from the real `art_tags` bulk file (2026-07-23) — pins the wire
    /// contract: comma-terminated one-object-per-line, `type: "illustration"`, taggings
    /// carrying `illustration_id` + fields we ignore (`weight`, `uri`, `aliases`, …).
    const REAL_LINE: &str = r#"{"object":"tag","id":"00b65114-abe0-4b1d-a8b5-f03a43d8f0ad","label":"uthgardt","slug":"uthgardt","type":"illustration","uri":"https://tagger.scryfall.com/tags/artwork/uthgardt","description":null,"parent_ids":["30aa8b34-2a80-4cfb-8dfb-8ea5757c3fa6"],"child_ids":["3ef6e704-f8f7-485b-b3ff-9555103704a1"],"aliases":[],"taggings":[{"illustration_id":"d8f6c122-c474-44b5-8df7-31798c6476ea","weight":"median"}]},"#;

    /// A verbatim line from the real `oracle_tags` bulk file (2026-12-08): `type:
    /// "oracle"`, taggings keyed on `oracle_id`, a description, aliases we ignore.
    const REAL_ORACLE_LINE: &str = r#"{"object":"tag","id":"00155182-3099-4742-be68-f8b4ea259d78","label":"tutor-creature-giant","slug":"tutor-creature-giant","type":"oracle","uri":"https://tagger.scryfall.com/tags/card/tutor-creature-giant","description":"Cards that tutor Giant cards.","parent_ids":["23fd5e7c-3ddc-49b0-818f-bd5fabb04d8f"],"child_ids":[],"aliases":["tutor-giant"],"taggings":[{"oracle_id":"2445e58b-87ed-4ab2-8209-a5e1f566fba7","weight":"median"}]}"#;

    #[test]
    fn parses_a_real_bulk_line() {
        let mut seen = HashSet::new();
        let input = parse_tag_line::<ArtTags>(REAL_LINE, &mut seen)
            .expect("valid json")
            .expect("kept");
        assert_eq!(input.scryfall_id, "00b65114-abe0-4b1d-a8b5-f03a43d8f0ad");
        assert_eq!(input.slug, "uthgardt");
        assert_eq!(input.label, "uthgardt");
        assert_eq!(input.description, None);
        assert_eq!(input.child_ids, ["3ef6e704-f8f7-485b-b3ff-9555103704a1"]);
        assert_eq!(input.taggings, ["d8f6c122-c474-44b5-8df7-31798c6476ea"]);

        // The same slug again is a defensive drop, not an error.
        assert!(
            parse_tag_line::<ArtTags>(REAL_LINE, &mut seen)
                .expect("valid")
                .is_none()
        );
    }

    #[test]
    fn parses_a_real_oracle_bulk_line() {
        let mut seen = HashSet::new();
        let input = parse_tag_line::<OracleTags>(REAL_ORACLE_LINE, &mut seen)
            .expect("valid json")
            .expect("kept");
        assert_eq!(input.scryfall_id, "00155182-3099-4742-be68-f8b4ea259d78");
        assert_eq!(input.slug, "tutor-creature-giant");
        assert_eq!(
            input.description.as_deref(),
            Some("Cards that tutor Giant cards.")
        );
        assert!(input.child_ids.is_empty());
        // Oracle taggings key on the gameplay identity.
        assert_eq!(input.taggings, ["2445e58b-87ed-4ab2-8209-a5e1f566fba7"]);
    }

    #[test]
    fn each_kind_drops_the_others_lines() {
        let mut seen = HashSet::new();
        // An art tag is not an oracle tag, and vice versa — each file feeds only its kind.
        assert!(
            parse_tag_line::<OracleTags>(REAL_LINE, &mut seen)
                .expect("valid")
                .is_none()
        );
        assert!(
            parse_tag_line::<ArtTags>(REAL_ORACLE_LINE, &mut seen)
                .expect("valid")
                .is_none()
        );
        // And a tagging carrying only the other kind's join id yields no target.
        let crossed =
            r#"{"id":"z","slug":"crossed","type":"oracle","taggings":[{"illustration_id":"i1"}]}"#;
        let input = parse_tag_line::<OracleTags>(crossed, &mut seen)
            .expect("valid")
            .expect("kept");
        assert!(input.taggings.is_empty());
    }

    #[test]
    fn skips_brackets_foreign_types_and_garbage() {
        let mut seen = HashSet::new();
        assert!(
            parse_tag_line::<ArtTags>("[", &mut seen)
                .expect("bracket")
                .is_none()
        );
        assert!(
            parse_tag_line::<ArtTags>("]", &mut seen)
                .expect("bracket")
                .is_none()
        );
        assert!(
            parse_tag_line::<ArtTags>("  ", &mut seen)
                .expect("blank")
                .is_none()
        );
        // An oracle tag sneaking into the art file is ignored, not ingested.
        let oracle = r#"{"id":"x","slug":"ramp","label":"Ramp","type":"oracle"},"#;
        assert!(
            parse_tag_line::<ArtTags>(oracle, &mut seen)
                .expect("valid")
                .is_none()
        );
        // A slugless tag can't be searched for; dropped.
        let slugless = r#"{"id":"y","label":"Nameless","type":"illustration"}"#;
        assert!(
            parse_tag_line::<ArtTags>(slugless, &mut seen)
                .expect("valid")
                .is_none()
        );
        // Garbage is an error the caller counts.
        assert!(parse_tag_line::<ArtTags>("{not json", &mut seen).is_err());
    }
}
