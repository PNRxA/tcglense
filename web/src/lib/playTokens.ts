import type { Card } from '@/lib/api'
import type { PlayAction } from '@/lib/api/play'
import { PLAY_TOKEN_COUNT_MAX } from '@/lib/playTable'

// The token dialog's pure half: which catalog search each mode runs, and how a catalog row
// (or a typed-in card) becomes a `create_token` the engine will accept.
//
// **Why three searches, not one.** The objects a card asks you to "create" or "get" are spread
// over the catalog under different type lines, and the search compiler matches `t:` as a
// substring of the stored `type_line` (`scryfall/search/compile/text.rs`):
//
// - ordinary tokens are `Token Creature — Soldier`, `Token Artifact — Treasure` → `t:token`;
// - emblems are `Emblem — Ajani` (layout `emblem`) → `t:emblem`;
// - dungeons (Tomb of Annihilation, Undercity) are `Dungeon` → `t:dungeon`;
// - the helper cards (The Monarch, The Initiative, The Ring, City's Blessing, Day // Night,
//   the energy / poison / experience reminders) are typed `Card` (`Card // Card` when
//   double-faced) → `t:card` — which the art-series memorabilia also are (`Card // Card`),
//   so those are cut with `-layout:art_series`.
//
// None of the last three carries "Token", which is why the old `t:token`-only search could
// never find them. They share one mode because each is a short, distinctive list; ordinary
// tokens keep their own, fast default. "Any card" is a token copy of a real card that is not
// on the table (a Mirror-style effect): every non-token, non-emblem, non-memorabilia printing,
// one row per card (`unique:cards`) so a reprinted staple doesn't fill the grid with itself.
export type TokenSearchMode = 'token' | 'helper' | 'card'

export const TOKEN_SEARCH_PREFIX: Record<TokenSearchMode, string> = {
  token: 't:token',
  helper: '(t:emblem or t:dungeon or t:card) -layout:art_series',
  card: 'not:token -layout:emblem -layout:art_series unique:cards',
}

/**
 * The full `q` a mode sends for what was typed. The term is grouped: implicit AND binds
 * tighter than `or` in the search grammar, so an ungrouped "Fact or Fiction" would put
 * everything after the `or` outside the mode's scope.
 */
export function tokenSearchQuery(mode: TokenSearchMode, term: string): string {
  const typed = term.trim()
  return typed ? `${TOKEN_SEARCH_PREFIX[mode]} (${typed})` : TOKEN_SEARCH_PREFIX[mode]
}

/**
 * The helper objects a table reaches for most, as one-tap picks. Each runs a name search in
 * the helper mode; a catalog without the printing (the offline dummy catalog, an ingest that
 * hasn't run) still gets a text card of the right name from the dialog's fallback, so a quick
 * pick never dead-ends. `term` is what is searched (a `//` would start a regex), `name` and
 * `typeLine` are what the fallback text card says.
 */
export interface TokenQuickPick {
  label: string
  term: string
  name: string
  typeLine: string
}

export const TOKEN_QUICK_PICKS: readonly TokenQuickPick[] = [
  { label: 'Monarch', term: 'Monarch', name: 'The Monarch', typeLine: 'Card' },
  { label: 'Initiative', term: 'Initiative', name: 'The Initiative', typeLine: 'Card' },
  { label: 'The Ring', term: 'The Ring', name: 'The Ring', typeLine: 'Card' },
  { label: "City's Blessing", term: "City's Blessing", name: "City's Blessing", typeLine: 'Card' },
  { label: 'Day / Night', term: 'Day', name: 'Day // Night', typeLine: 'Card // Card' },
]

/** The quick pick a typed term stands for, if any (case-insensitive). */
export function quickPickFor(term: string): TokenQuickPick | null {
  const needle = term.trim().toLowerCase()
  return TOKEN_QUICK_PICKS.find((pick) => pick.term.toLowerCase() === needle) ?? null
}

// The engine's bounds (`api/src/play/engine/cards.rs`): a name or type line over
// `MAX_TOKEN_TEXT` chars, or a P/T over `MAX_TOKEN_PT`, refuses the **whole** action, so
// everything is clamped here instead. Counted in code points, as Rust's `chars().count()`.
export const PLAY_TOKEN_TEXT_MAX = 120
export const PLAY_TOKEN_PT_MAX = 16
/** The typed-in name keeps its historical, shorter cap (it is a label, not a card's name). */
export const PLAY_TOKEN_TYPED_NAME_MAX = 64
/** `MAX_TOKEN_CARD_ID`: a catalog external id (a UUID) is far inside it. */
export const PLAY_TOKEN_CARD_ID_MAX = 64

/** Trim and cut to `max` code points (an ellipsis marks a cut); empty → null. */
export function clampTokenText(value: string | null | undefined, max: number): string | null {
  const trimmed = (value ?? '').trim()
  if (!trimmed) return null
  const points = Array.from(trimmed)
  if (points.length <= max) return trimmed
  return `${points
    .slice(0, max - 1)
    .join('')
    .trimEnd()}…`
}

/** The count field, clamped to 1..=20 (anything unreadable is 1). */
export function clampTokenCount(value: unknown): number {
  const n = Number(value)
  if (!Number.isFinite(n)) return 1
  return Math.min(PLAY_TOKEN_COUNT_MAX, Math.max(1, Math.round(n)))
}

const COLOR_LETTERS = ['W', 'U', 'B', 'R', 'G'] as const

/** Colour letters, deduplicated, in WUBRG order — the engine refuses a repeat. */
export function tokenColors(letters: Iterable<string>): string[] {
  const seen = new Set(Array.from(letters, (letter) => letter.toUpperCase()))
  return COLOR_LETTERS.filter((letter) => seen.has(letter))
}

/** Colours from a mana cost's symbols (`{1}{U}`, `{W/P}`, `{G/U}`). */
function colorsFromCost(cost: string | null | undefined): string[] {
  const symbols = (cost ?? '').match(/\{[^}]*\}/g) ?? []
  return tokenColors(symbols.flatMap((symbol) => symbol.slice(1, -1).split('/')))
}

/** Layouts whose card is one object with two names printed side by side (one image). */
const BOTH_HALVES_LAYOUTS = new Set(['split'])

export type CreateTokenAction = Extract<PlayAction, { type: 'create_token' }>

/**
 * A catalog row as a `create_token`: one face, because the engine builds a token with a
 * single face and only the front image.
 *
 * - A **split** card (Fire // Ice) keeps its full name and type line — the image shows both
 *   halves, and there is no "front".
 * - Every other multi-faced layout (transform, modal DFC, flip, adventure, a double-faced
 *   token like Day // Night) is its **front face**: name, type line and P/T, because that is
 *   the face the image shows and the copy enters as. It can't be turned over at the table
 *   (the token has one face).
 * - Colours: the row's own, else the front face's mana cost (a DFC's colours live on its faces
 *   upstream, so the row's are often empty).
 */
export function tokenFromCard(card: Card, count: unknown): CreateTokenAction {
  const front = card.faces.length > 1 ? card.faces[0] : undefined
  const useFront = front !== undefined && !BOTH_HALVES_LAYOUTS.has(card.layout ?? '')
  const name = (useFront ? front?.name : null) || card.name
  const typeLine = useFront ? (front?.type_line ?? card.type_line) : card.type_line
  const power = useFront ? front?.power : card.power
  const toughness = useFront ? front?.toughness : card.toughness
  const colors =
    card.colors.length > 0 ? tokenColors(card.colors) : colorsFromCost(front?.mana_cost)
  return {
    type: 'create_token',
    name: clampTokenText(name, PLAY_TOKEN_TEXT_MAX) ?? 'Token',
    // An id that wouldn't fit is dropped rather than refused: the copy renders as text. So
    // is the id of a printing with no image — the engine reads "has an id" as "has art", and
    // the table would draw a broken image instead of the text card.
    card_id: card.has_image && card.id.length <= PLAY_TOKEN_CARD_ID_MAX ? card.id : null,
    type_line: clampTokenText(typeLine, PLAY_TOKEN_TEXT_MAX),
    power_toughness:
      power && toughness ? clampTokenText(`${power}/${toughness}`, PLAY_TOKEN_PT_MAX) : null,
    colors,
    // No position: each token takes the next free slot of its type's row, side by side.
    x: null,
    y: null,
    count: clampTokenCount(count),
  }
}

/** What "Write one out" typed, as a `create_token` (null when there is no name). */
export function tokenFromText(
  fields: { name: string; typeLine: string; powerToughness: string; colors: string },
  count: unknown,
): CreateTokenAction | null {
  const name = clampTokenText(fields.name, PLAY_TOKEN_TYPED_NAME_MAX)
  if (!name) return null
  return {
    type: 'create_token',
    name,
    card_id: null,
    type_line: clampTokenText(fields.typeLine, PLAY_TOKEN_TEXT_MAX),
    power_toughness: clampTokenText(fields.powerToughness, PLAY_TOKEN_PT_MAX),
    colors: tokenColors(fields.colors.split('')),
    x: null,
    y: null,
    count: clampTokenCount(count),
  }
}
