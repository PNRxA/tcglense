import type { Component } from 'vue'
import { HeartPulse, PackageOpen, Swords, Trophy } from '@lucide/vue'

/**
 * The tools registry — the play aids that sit beside the catalog rather than inside it.
 *
 * A registry rather than hand-written pages, for the same reason `lib/deckFormats.ts` is one:
 * the `/tools` hub, each game's `/tools/{game}` index, the nav dropdown and the prefetch warm
 * list all need the same list, and a second tool (or a second game's tools) should be a data
 * entry rather than four edits.
 *
 * Keyed by game slug because a tool is only meaningful for the games it applies to — a life
 * counter belongs to MTG's rules, not to every catalog TCGLense might carry.
 */
export interface ToolEntry {
  /** URL slug under `/tools/{game}/`. */
  slug: string
  name: string
  /** One line: what it does for you, on the tile and in the nav. */
  blurb: string
  icon: Component
  /**
   * Maturity tag, shown as a chip beside the name everywhere the tool is offered. Omitted =
   * finished; `'alpha'` = usable but still settling, expect rough edges and changes.
   */
  stage?: ToolStage
}

/** The one vocabulary of maturity tags; `TOOL_STAGE_LABELS` spells each for the chip. */
export type ToolStage = 'alpha'

export const TOOL_STAGE_LABELS: Readonly<Record<ToolStage, string>> = {
  alpha: 'Alpha',
}

export const TOOLS: Readonly<Record<string, ToolEntry[]>> = {
  mtg: [
    {
      slug: 'life',
      name: 'Life counter',
      blurb:
        'Count life for a table of up to six, keep the gain/loss history, and build a ' +
        'win record for your decks.',
      icon: HeartPulse,
    },
    {
      slug: 'leagues',
      name: 'Leagues',
      blurb:
        'Run a pod or a league: pair rounds, play each table on the life counter, and keep ' +
        'standings and per-deck win rates.',
      icon: Trophy,
    },
    {
      slug: 'play',
      name: 'Play online',
      blurb:
        'Open a table, share the link, and play a manual game with friends — your decks, ' +
        'any precon, or a pasted list. Guests need no account.',
      icon: Swords,
      stage: 'alpha',
    },
    {
      slug: 'draft',
      name: 'Draft with AI bots',
      blurb:
        'Crack booster packs around a table of AI drafters, pick a pool, then play the deck ' +
        'you drafted at the online table.',
      icon: PackageOpen,
      stage: 'alpha',
    },
  ],
}

/** The tools available for a game (empty for a game with none — the index says so). */
export function toolsFor(game: string): ToolEntry[] {
  return TOOLS[game] ?? []
}

export function toolsPath(game: string): string {
  return `/tools/${encodeURIComponent(game)}`
}

export function toolPath(game: string, slug: string): string {
  return `${toolsPath(game)}/${slug}`
}

/** The life counter's own paths, spelled once so the views and nav can't drift. */
export const lifePath = (game: string): string => toolPath(game, 'life')
export const lifeSessionPath = (game: string, sessionId: number): string =>
  `${lifePath(game)}/${sessionId}`
export const lifeDeckStatsPath = (game: string): string => `${lifePath(game)}/decks`

/** The league tracker's paths — a list, then one league (its games live on the life counter). */
export const leaguesPath = (game: string): string => toolPath(game, 'leagues')
export const leaguePath = (game: string, leagueId: number): string =>
  `${leaguesPath(game)}/${leagueId}`

/**
 * The play table's paths. The room code is the invite: it is the one thing a player is given
 * (pasted into the hub's join box, or followed as a link), so it is the route's own param
 * rather than a query string.
 */
export const playPath = (game: string): string => toolPath(game, 'play')
export const playRoomPath = (game: string, code: string): string =>
  `${playPath(game)}/${encodeURIComponent(code.toUpperCase())}`

/**
 * The draft table's paths. A draft is the caller's own (session-only), addressed by its id;
 * `?draft_product=` preselects a product on the hub (not `?product=`, which
 * opens the global product modal) (the pack opener's "Draft this" link).
 */
export const draftPath = (game: string): string => toolPath(game, 'draft')
export const draftSessionPath = (game: string, id: number): string => `${draftPath(game)}/${id}`
