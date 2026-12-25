import type { BuildableSort, DeckCardEntry, DeckSection, PreconCardEntry } from '@/lib/api'
import { statsPagePath } from '@/lib/statsPages'

// A precon's cards, in the shape the deck views already render.
//
// The API states a precon in **boards** (`commander` / `main` / `side`) with one finish per
// row; a deck page renders **sections** with a regular+foil pair per card. Adapting one to
// the other here is what lets the precon page reuse the whole deck display engine —
// `useDeckCardDisplay`'s filters, `DeckSectionNav`, `DeckCardRow`, `DeckTextList`, the card
// size preference — instead of growing a second, subtly different deck renderer.
//
// The board vocabulary is **mirrored** from the API (`entities::precon_deck_card::PreconBoard`),
// like `lifeLayout.ts` mirrors the life-counter layouts and `legality.ts` the format table: a
// board added on one side only would render here as an unnamed bucket. The tests below pin
// the list, so a fourth board fails here rather than showing up blank in the UI.

/** Where a game's preconstructed decks live. They're catalog data but they sit *inside* the
 *  deck section (that's the point — your decks and the published ones, side by side), so the
 *  path isn't derivable from the section prefix the way `/cards/{game}` is. The nav registry
 *  and the all-games hub both build it from here rather than spelling it out. */
export function preconsPath(game: string): string {
  return `/decks/${encodeURIComponent(game)}/precons`
}

/** Every precon, flat or grouped: the page that reads `?q=`, `?sort=` and the filters. The
 *  {@link preconsPath} landing reads none of them. */
export function allPreconsPath(game: string): string {
  return `${preconsPath(game)}/all`
}

/** The precons ranked by how much of each the reader owns. */
export function buildablePreconsLocation(game: string) {
  return { path: allPreconsPath(game), query: { sort: 'share' satisfies BuildableSort } }
}

/** One precon's page, addressed by its slug. */
export function preconPath(game: string, slug: string): string {
  return `${preconsPath(game)}/${encodeURIComponent(slug)}`
}

/** A game's precon catalog stats page (`GET /api/games/{game}/stats/precons`) — the stats
 *  hub's `precons` entry (`lib/statsPages`), so the path is built the way its siblings' are. */
export function preconStatsPath(game: string): string {
  return statsPagePath(game, 'precons')
}

/** The boards a published decklist is stated in, in reading order. */
export const PRECON_BOARDS = ['commander', 'main', 'side'] as const

export type PreconBoard = (typeof PRECON_BOARDS)[number]

/** Section heading per board. "Deck" rather than "Mainboard" reads right next to a command
 *  zone, and matches how a precon's own packaging describes itself. */
const BOARD_LABEL: Readonly<Record<PreconBoard, string>> = {
  commander: 'Command zone',
  main: 'Deck',
  side: 'Sideboard',
}

/** Synthetic section ids, assigned by board order. A precon has no `deck_sections` rows, but
 *  the deck display engine keys everything on a numeric section id — these are that key, and
 *  they are stable for a given board so a nav anchor doesn't move between renders. */
function boardSectionId(board: PreconBoard): number {
  return PRECON_BOARDS.indexOf(board)
}

/** Whether a board string is one this build knows how to render. */
function isKnownBoard(board: string): board is PreconBoard {
  return (PRECON_BOARDS as readonly string[]).includes(board)
}

/** A precon's cards as deck sections + deck card entries.
 *
 * Only boards that actually carry cards become sections, so a 60-card starter deck shows no
 * empty "Command zone" heading. An unknown board (the API added one this build doesn't know)
 * is **kept**, filed under its raw name rather than dropped: a card missing from a decklist is
 * a worse failure than an oddly-named section.
 *
 * A precon row is one finish, and a board may list the **same printing in both** (a Jumpstart
 * theme's foil rare beside its non-foil copy, a bundle land pack's foil basics) — so the rows
 * of a printing fold into one entry carrying the deck card's regular/foil pair. That is the
 * same fold the copy endpoint performs server-side, so this page and the deck you copy from it
 * show the same counts; it also keeps `card.id + section_id` unique, which is what the `v-for`
 * keys below are built from.
 */
export function preconBoards(cards: PreconCardEntry[]): {
  sections: DeckSection[]
  entries: DeckCardEntry[]
} {
  const entries: DeckCardEntry[] = []
  const seen = new Map<number, string>()
  // Unknown boards get ids past the known ones, in first-seen order.
  const unknownIds = new Map<string, number>()
  // Where each `(section, printing)` already sits in `entries`, so a second finish of the same
  // printing merges into it rather than becoming a second tile with the same key.
  const indexByKey = new Map<string, number>()

  for (const card of cards) {
    let sectionId: number
    let name: string
    if (isKnownBoard(card.board)) {
      sectionId = boardSectionId(card.board)
      name = BOARD_LABEL[card.board]
    } else {
      sectionId = unknownIds.get(card.board) ?? PRECON_BOARDS.length + unknownIds.size
      unknownIds.set(card.board, sectionId)
      name = card.board
    }
    seen.set(sectionId, name)

    const regular = card.foil ? 0 : card.quantity
    const foil = card.foil ? card.quantity : 0
    const key = `${sectionId}:${card.card.id}`
    const existing = indexByKey.get(key)
    if (existing !== undefined) {
      entries[existing]!.quantity += regular
      entries[existing]!.foil_quantity += foil
      continue
    }
    indexByKey.set(key, entries.length)
    entries.push({
      card: card.card,
      section_id: sectionId,
      quantity: regular,
      foil_quantity: foil,
    })
  }

  const sections: DeckSection[] = [...seen.entries()]
    .sort(([a], [b]) => a - b)
    .map(([id, name]) => ({
      id,
      name,
      position: id,
      // Nothing a precon ships is "being considered" — a sideboard is a real sideboard.
      is_maybeboard: false,
    }))
  return { sections, entries }
}
