import type { LocationQuery, LocationQueryValue } from 'vue-router'
import type { Card, DraftCardView, DraftDeckSummary, PackEv } from '@/lib/api'
import {
  DRAFT_MAX_BOT_SEAT,
  DRAFT_MAX_PACKS,
  DRAFT_MAX_PLAYERS,
  DRAFT_MIN_PACKS,
  DRAFT_MIN_PLAYERS,
  MAX_OPENING_PACKS,
} from '@/lib/api'

// The draft table's pure helpers: the table-size guard, how picks are grouped on screen, and
// the sentence a user gives their AI assistant. Kept out of the components so each is one
// tested function rather than a template expression.

// ---------- Table size ----------

/**
 * Why a `players × packs` table can't be dealt, or null when it can — the server's rule
 * (`product_draft_packs`). The deal is that many packs off the pack opener, which opens
 * **whole copies** of the product: `ceil(needed / packsPerCopy) × packsPerCopy` packs, at most
 * `MAX_OPENING_PACKS` (a 24-pack box deals a 24-pack table, but 30 packs is two boxes, 48).
 * Without `packsPerCopy` (the product's booster data not loaded yet) only the plain
 * `needed ≤ MAX_OPENING_PACKS` half can be checked; the server checks it all again and its 422
 * is shown verbatim.
 */
export function draftTableProblem(
  players: number,
  packs: number,
  packsPerCopy?: number | null,
): string | null {
  if (!Number.isInteger(players) || players < DRAFT_MIN_PLAYERS || players > DRAFT_MAX_PLAYERS) {
    return `A table seats ${DRAFT_MIN_PLAYERS} to ${DRAFT_MAX_PLAYERS} players, you included.`
  }
  if (!Number.isInteger(packs) || packs < DRAFT_MIN_PACKS || packs > DRAFT_MAX_PACKS) {
    return `Each player opens ${DRAFT_MIN_PACKS} to ${DRAFT_MAX_PACKS} packs.`
  }
  const total = players * packs
  if (total > MAX_OPENING_PACKS) {
    return (
      `${players} players × ${packs} packs is ${total} packs, and the pack opener deals at ` +
      `most ${MAX_OPENING_PACKS} at once. Seat fewer players or open fewer packs each.`
    )
  }
  if (packsPerCopy && Number.isInteger(packsPerCopy) && packsPerCopy > 0) {
    const copies = Math.ceil(total / packsPerCopy)
    const opened = copies * packsPerCopy
    if (opened > MAX_OPENING_PACKS) {
      return (
        `${total} packs means opening ${copies} of this product (${opened} packs — it opens ` +
        `${packsPerCopy} a copy), and the pack opener deals at most ${MAX_OPENING_PACKS} at ` +
        `once. Seat fewer players or open fewer packs each.`
      )
    }
  }
  return null
}

/** How many packs one copy of a product opens, from its EV answer's packs (null if unknown). */
export function packsPerCopy(
  packs: readonly Pick<PackEv, 'quantity'>[] | null | undefined,
): number | null {
  if (!packs?.length) return null
  return packs.reduce((sum, pack) => sum + Math.max(0, pack.quantity), 0)
}

// ---------- Which products can be drafted ----------

/** MTGJSON booster codes a draft is played with — mirrors the server's `DRAFT_BOOSTER_CODES`. */
export const DRAFT_BOOSTER_CODES: readonly string[] = ['play', 'draft', 'default']

/**
 * Whether a product's booster data says it can be drafted: it opens at least one booster,
 * every one is draft-style, and one copy opens no more than `MAX_OPENING_PACKS` (a case of
 * boxes can't deal even a two-seat table) — the same rule the server's draftable list filters
 * on (`draftable_product_condition`), read off the EV answer the product page already fetched.
 */
export function isDraftable(
  packs: readonly Pick<PackEv, 'booster_code' | 'quantity'>[] | null | undefined,
) {
  if (!packs?.length) return false
  const perCopy = packsPerCopy(packs) ?? 0
  return (
    perCopy > 0 &&
    perCopy <= MAX_OPENING_PACKS &&
    packs.every((pack) => DRAFT_BOOSTER_CODES.includes(pack.booster_code))
  )
}

// ---------- Progress ----------

export interface DraftProgress {
  round: number
  packs_per_player: number
  pick_in_round: number
  status: string
}

/** "Pack 2 of 3 · pick 5" while drafting; "Draft complete" after. */
export function draftProgressLabel(view: DraftProgress): string {
  if (view.status === 'complete') return 'Draft complete'
  return `Pack ${view.round} of ${view.packs_per_player} · pick ${view.pick_in_round}`
}

// ---------- Grouping picks ----------

export type PickGrouping = 'color' | 'cmc'

export interface PickGroup {
  key: string
  label: string
  /** The cards in the group, each with its position in the original `picks`. */
  cards: { view: DraftCardView; index: number }[]
}

const COLOR_ORDER = ['W', 'U', 'B', 'R', 'G'] as const
const COLOR_LABELS: Record<string, string> = {
  W: 'White',
  U: 'Blue',
  B: 'Black',
  R: 'Red',
  G: 'Green',
  multi: 'Multicolour',
  colorless: 'Colourless',
  land: 'Lands',
}

function isLand(card: Pick<Card, 'type_line'>): boolean {
  return /\bLand\b/.test(card.type_line ?? '')
}

/** Which colour group a card sits in: a land first, then its colours (multi / colourless). */
export function colorGroupOf(card: Pick<Card, 'colors' | 'type_line'>): string {
  if (isLand(card)) return 'land'
  const colors = card.colors.filter((c) => (COLOR_ORDER as readonly string[]).includes(c))
  if (colors.length > 1) return 'multi'
  return colors[0] ?? 'colorless'
}

/** Mana-value bucket: lands apart, then 0–1, 2, … 6+. */
export function cmcGroupOf(card: Pick<Card, 'cmc' | 'type_line'>): string {
  if (isLand(card)) return 'land'
  const cmc = Math.max(0, Math.floor(card.cmc ?? 0))
  if (cmc <= 1) return '1'
  return cmc >= 6 ? '6' : String(cmc)
}

const COLOR_KEYS = [...COLOR_ORDER, 'multi', 'colorless', 'land']
const CMC_KEYS = ['1', '2', '3', '4', '5', '6', 'land']
const CMC_LABELS: Record<string, string> = {
  '1': '0–1',
  '2': '2',
  '3': '3',
  '4': '4',
  '5': '5',
  '6': '6+',
  land: 'Lands',
}

/**
 * The picks grouped by colour or by mana value, groups in a fixed order (WUBRG, multi,
 * colourless, lands — or the curve), empty groups dropped. Inside a group cards sort by mana
 * value then name, so a pool reads like a deck list rather than a pick log.
 */
export function groupPicks(picks: readonly DraftCardView[], by: PickGrouping): PickGroup[] {
  const keyOf = by === 'color' ? colorGroupOf : cmcGroupOf
  const order = by === 'color' ? COLOR_KEYS : CMC_KEYS
  const labels = by === 'color' ? COLOR_LABELS : CMC_LABELS
  const buckets = new Map<string, PickGroup['cards']>()
  picks.forEach((view, index) => {
    const key = keyOf(view.card)
    const bucket = buckets.get(key) ?? []
    bucket.push({ view, index })
    buckets.set(key, bucket)
  })
  return order
    .filter((key) => buckets.has(key))
    .map((key) => ({
      key,
      label: labels[key] ?? key,
      cards: [...(buckets.get(key) ?? [])].sort(
        (a, b) =>
          (a.view.card.cmc ?? 0) - (b.view.card.cmc ?? 0) ||
          a.view.card.name.localeCompare(b.view.card.name),
      ),
    }))
}

/** A seat's picks split into what its auto-built deck plays and what it leaves out. */
export function splitByDeck(
  picks: readonly DraftCardView[],
  deck: Pick<DraftDeckSummary, 'main'> | null,
): { main: DraftCardView[]; sideboard: DraftCardView[] } {
  if (!deck) return { main: [], sideboard: [...picks] }
  const inMain = new Set(deck.main)
  return {
    main: picks.filter((_, index) => inMain.has(index)),
    sideboard: picks.filter((_, index) => !inMain.has(index)),
  }
}

// ---------- The AI opponent ----------

/**
 * What to ask the user's AI assistant, so it sits down with a bot's drafted deck: it joins
 * the room (`join_play_room`) and loads the deck with `load_play_deck`'s `draft_id` +
 * `draft_seat`. Without a room code yet (the draft page, before a room exists) the sentence
 * leaves the code to follow.
 */
export function assistantDraftSentence(opts: {
  code?: string | null
  draftId: number
  botSeat: number
}): string {
  const room = opts.code ? `my play room ${opts.code.toUpperCase()}` : 'the play room I open next'
  return `Join ${room} and load Bot ${opts.botSeat}'s deck from draft ${opts.draftId}.`
}

function first(value: LocationQueryValue | LocationQueryValue[] | undefined): string | null {
  return Array.isArray(value) ? (value[0] ?? null) : (value ?? null)
}

function positiveInt(raw: string | null, max: number): number | null {
  if (!raw || !/^\d+$/.test(raw)) return null
  const value = Number(raw)
  return value >= 1 && value <= max ? value : null
}

/** A finished draft and the bot whose deck the assistant should bring to a room. */
export interface DraftContext {
  draftId: number
  botSeat: number
}

/**
 * The draft context a play room's URL carries (`?draft=<id>&bot=<seat>`), set by the draft
 * page's "Play against the bots" so the lobby's assistant hint can name the deck. A missing
 * or malformed `bot` falls back to Bot 1; a malformed `draft` is no context at all.
 */
export function draftContextFromQuery(query: LocationQuery): DraftContext | null {
  const draftId = positiveInt(first(query.draft), Number.MAX_SAFE_INTEGER)
  if (draftId === null) return null
  return { draftId, botSeat: positiveInt(first(query.bot), DRAFT_MAX_BOT_SEAT) ?? 1 }
}

/** The play room's label for a draft game, held to the server's 60-character label cap. */
export function draftRoomLabel(productName: string): string {
  const label = `${productName} draft`
  return [...label].length > 60 ? `${[...label].slice(0, 59).join('')}…` : label
}
