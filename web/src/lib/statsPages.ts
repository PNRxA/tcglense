import type { Component } from 'vue'
import { ChartPie, History, Trophy } from '@lucide/vue'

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
      'How the game has grown, year by year — sets and new cards released, and how the card ' +
      'pool has changed shape.',
    icon: History,
    to: (game) => statsPagePath(game, 'timeline'),
  },
  {
    key: 'records',
    title: 'Records',
    description:
      'The extremes of the catalog — the biggest, costliest, longest and most reprinted cards.',
    icon: Trophy,
    to: (game) => statsPagePath(game, 'records'),
  },
  {
    key: 'color-pie',
    title: 'Colour pie in practice',
    description:
      'What each colour actually gets — how card types, keywords and costs split across the pie.',
    icon: ChartPie,
    to: (game) => statsPagePath(game, 'color-pie'),
  },
]

/** A stats page by key — the sub-page views read their own tile copy from here, so the
 * landing's wording and the page's heading can't drift apart. */
export function statsPage(key: string): StatsPage {
  const page = STATS_PAGES.find((p) => p.key === key)
  if (!page) throw new Error(`no stats page \`${key}\``)
  return page
}
