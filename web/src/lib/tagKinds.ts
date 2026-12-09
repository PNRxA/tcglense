import type { TagKind } from '@/lib/api'

// The user-facing wording for each Tagger tag vocabulary — the one place the tag
// components (TagFilter, TagBrowser, CardTags) differ by kind. Everything else about the
// two vocabularies (routes, query hooks, search keys) is parameterised by the same
// `TagKind`, so a component takes `kind` and reads its copy from here.
//
// Scryfall's Tagger calls oracle tags "function" tags (what a card *does* — ramp,
// removal, card draw), so that is the name the UI uses; "oracle" stays the wire name.

export interface TagKindCopy {
  /** The advanced-search field label. */
  label: string
  /** Singular noun for aria labels and messages (`Remove art tag squirrel`). */
  noun: string
  /** The filter input's placeholder. */
  placeholder: string
  /** What a tag's `count` counts — spelled out wherever a bare number would be read as
   * a search-result count. */
  countUnit: string
  /** The tag browser's lead-in, before "Pick any number of tags…". */
  browseDescription: string
  /** The card page panel's heading. */
  panelTitle: string
  /** The card page panel's one-line explanation. */
  panelDescription: string
}

export const TAG_KIND_COPY: Record<TagKind, TagKindCopy> = {
  art: {
    label: 'Art tags',
    noun: 'art tag',
    placeholder: 'e.g. squirrel',
    countUnit: 'artworks',
    browseDescription: "Community Tagger labels for what a card's artwork depicts.",
    panelTitle: 'Artwork tags',
    panelDescription:
      'Community Tagger labels for what this artwork depicts — pick one to search every card ' +
      'sharing it.',
  },
  oracle: {
    label: 'Function tags',
    noun: 'function tag',
    placeholder: 'e.g. ramp',
    countUnit: 'cards',
    browseDescription:
      'Community Tagger labels for what a card does — ramp, removal, card draw and more.',
    panelTitle: 'Function tags',
    panelDescription:
      'Community Tagger labels for what this card does — pick one to search every card ' +
      'sharing it.',
  },
}
