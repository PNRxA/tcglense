import type { LocationQuery, LocationQueryRaw } from 'vue-router'
import type { SharedCard, SharedCardDeck, SharedCards, SharedCardsScope } from '@/lib/api'

// Cards shared between decks (issue #762): the cards you hold that two or more of your decks
// run in more copies between them than you own. Two pure halves live here — the shared view's
// scope as it rides the URL (so a scope is a link and the back button undoes a change), and
// the deck page's per-row marker, matched off the all-decks read.

/** The most decks one hand-picked scope may name — the API's own cap. */
export const MAX_SHARED_SCOPE_DECKS = 200

function firstValue(raw: LocationQuery[string] | undefined): string | null {
  const value = Array.isArray(raw) ? raw[0] : raw
  return typeof value === 'string' ? value : null
}

function positiveInt(raw: string): number | null {
  if (!/^\d+$/.test(raw.trim())) return null
  const value = Number(raw)
  return Number.isSafeInteger(value) && value > 0 ? value : null
}

/** The scope a route query names: `?folder=<id>`, or `?decks=<id>,<id>,…`, else every deck.
 * Junk is dropped rather than turned into an error page — a link that has rotted to
 * `?decks=nope` reads as every deck — and a folder wins over a list (the API refuses both). */
export function parseSharedScope(query: LocationQuery): SharedCardsScope {
  const folder = firstValue(query.folder)
  const folderId = folder === null ? null : positiveInt(folder)
  if (folderId !== null) return { kind: 'folder', id: folderId }

  const decks = firstValue(query.decks)
  if (decks !== null) {
    const ids: number[] = []
    for (const part of decks.split(',')) {
      const id = positiveInt(part)
      if (id !== null && !ids.includes(id)) ids.push(id)
    }
    if (ids.length > 0) return { kind: 'decks', ids: ids.slice(0, MAX_SHARED_SCOPE_DECKS) }
  }
  return { kind: 'all' }
}

/** The route query that names `scope` — `parseSharedScope`'s inverse. Every deck is the bare
 * path, so the default link carries nothing. */
export function sharedScopeQuery(scope: SharedCardsScope): LocationQueryRaw {
  if (scope.kind === 'folder') return { folder: String(scope.id) }
  if (scope.kind === 'decks') return { decks: scope.ids.join(',') }
  return {}
}

/** What a deck page's row needs to say about a contended copy. */
export interface DeckRowContention {
  name: string
  owned: number
  required: number
  shortBy: number
  /** Copies this deck runs. */
  quantity: number
  /** The other decks that want the same copies, as the read lists them. */
  others: SharedCardDeck[]
}

/** The rows of deck `deckId` whose copies another deck wants too, by external card id — off
 * the all-decks shared-cards read. A row matches when one of the entry's decks is this deck
 * and lists the row's printing among the ones it runs, so a deck running two printings of a
 * contended card marks both rows. */
export function deckRowContention(
  shared: readonly SharedCard[],
  deckId: number,
): Map<string, DeckRowContention> {
  const rows = new Map<string, DeckRowContention>()
  for (const entry of shared) {
    const mine = entry.decks.find((deck) => deck.id === deckId)
    if (!mine) continue
    const contention: DeckRowContention = {
      name: entry.card.name,
      owned: entry.owned,
      required: entry.required,
      shortBy: entry.short_by,
      quantity: mine.quantity,
      others: entry.decks.filter((deck) => deck.id !== deckId),
    }
    for (const cardId of mine.card_ids) rows.set(cardId, contention)
  }
  return rows
}

function copies(n: number): string {
  return `${n} ${n === 1 ? 'copy' : 'copies'}`
}

/** The marker's accessible label and tooltip: which other decks want the copies, and how
 * many are short of every deck having its own. */
export function contentionLabel(c: DeckRowContention): string {
  const others = c.others.map((deck) => `${deck.name} (${deck.quantity})`).join(', ')
  return (
    `Shared with ${others}. You own ${copies(c.owned)} of ${c.name} and your decks run ` +
    `${c.required} — ${c.shortBy} short of building them all at once.`
  )
}

/** The page's size line: "3 cards · 5 copies short across 4 decks". */
export function sharedTotalsLine(totals: SharedCards['totals'], deckCount: number): string {
  const cards = `${totals.cards} card${totals.cards === 1 ? '' : 's'}`
  const short = `${totals.copies_short} ${totals.copies_short === 1 ? 'copy' : 'copies'} short`
  return `${cards} · ${short} across ${deckCount} decks`
}
