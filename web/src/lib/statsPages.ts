import type { Component } from 'vue'
import {
  Boxes,
  ChartPie,
  Crown,
  History,
  Palette,
  Repeat,
  Tags,
  TextSearch,
  Trophy,
} from '@lucide/vue'

// The catalog-statistics section's registry: where its pages live and the one list of them.
// A registry rather than hand-written tiles, for the same reason `lib/tools.ts` is one — each
// stats page is a data entry here (one object appended to `STATS_PAGES`), and the game's
// landing (`/stats/{game}`) renders straight from it, so a new page never edits the landing.

/** The all-games hub. */
export const STATS_HUB_PATH = '/stats'

/** Where a game's stats landing lives. The nav registry and the all-games hub build this. */
export function statsPath(game: string): string {
  return `${STATS_HUB_PATH}/${encodeURIComponent(game)}`
}

/** Where one of a game's stats pages lives (`slug` is a fixed path segment, never user input). */
export function statsPagePath(game: string, slug: string): string {
  return `${statsPath(game)}/${slug}`
}

/** One page of a game's catalog statistics, as its landing tile shows it. */
export interface StatsPage {
  /** Stable id: the tile's key and a test handle. */
  key: string
  title: string
  /** One line: what the page answers, on the tile. */
  description: string
  icon: Component
  /** The page's path for a game. */
  to: (game: string) => string
}

/** Every stats page, in landing order. Append a page here; the landing needs no edit. */
export const STATS_PAGES: readonly StatsPage[] = [
  {
    key: 'timeline',
    title: 'Magic over time',
    description:
      'Year by year: printings, new cards and sets released, and how mana value, colours, ' +
      'creature size, rules text and keywords have shifted.',
    icon: History,
    to: (game) => statsPagePath(game, 'timeline'),
  },
  {
    key: 'records',
    title: 'Records',
    description:
      'The catalog’s extremes — the longest names and rules text, the biggest creatures, the ' +
      'most reprinted cards and the oldest never reprinted.',
    icon: Trophy,
    to: (game) => statsPagePath(game, 'records'),
  },
  {
    key: 'color-pie',
    title: 'Colour pie in practice',
    description:
      'What each colour actually does — removal, card draw, ramp and more, by share of each ' +
      'colour’s cards.',
    icon: ChartPie,
    to: (game) => statsPagePath(game, 'color-pie'),
  },
  {
    key: 'function-tags',
    title: 'Function tags',
    description:
      'The whole function-tag vocabulary over the catalog — the most common tags, how they ' +
      'have changed over the years, and by rarity and card type.',
    icon: Tags,
    to: (game) => statsPagePath(game, 'function-tags'),
  },
  {
    key: 'tags',
    title: 'Browse tags',
    description:
      'Search and sort every function tag and art tag, each with how many cards or artworks ' +
      'carry it and a link to them.',
    icon: TextSearch,
    to: (game) => statsPagePath(game, 'tags/function'),
  },
  {
    key: 'reprints',
    title: 'Reprint watch',
    description:
      'Most-reprinted cards, what’s due for a reprint, the Reserved List and price gaps ' +
      'between printings.',
    icon: Repeat,
    to: (game) => statsPagePath(game, 'reprints'),
  },
  {
    key: 'artists',
    title: 'Artists & art',
    description:
      'Who illustrated the catalog — the most prolific artists by printings and artworks, ' +
      'their active years and signature subjects — and what the art depicts.',
    icon: Palette,
    to: (game) => statsPagePath(game, 'artists'),
  },
  {
    key: 'precons',
    title: 'Preconstructed decks',
    description:
      'Every precon at once — the cards they ship most, releases by year and type, ' +
      'colour-identity coverage and estimated value against MSRP.',
    icon: Boxes,
    to: (game) => statsPagePath(game, 'precons'),
  },
  {
    key: 'commander',
    title: 'Commander landscape',
    description:
      'Every card that can lead a Commander deck, by colour identity and year — with the most ' +
      'popular commanders, the combo database and the Game Changers list.',
    icon: Crown,
    to: (game) => statsPagePath(game, 'commander'),
  },
]

/** A stats page by key — the sub-page views read their own tile copy from here, so the
 * landing's wording and the page's heading can't drift apart. */
export function statsPage(key: string): StatsPage {
  const page = STATS_PAGES.find((p) => p.key === key)
  if (!page) throw new Error(`no stats page \`${key}\``)
  return page
}
