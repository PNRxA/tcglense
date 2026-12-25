import type { CollectionRotation, DeckRotation, DeckRotationSummary } from '@/lib/api'
import { plural } from '@/lib/plural'
import { parseReleaseDate } from '@/lib/releaseDate'

// The wording of the Standard rotation warnings: the deck page's notice and overview chip, a
// deck tile's badge, the collection landing's banner and the browse filter it links to. Which
// cards leave, when, and with which sets is all the server's answer (`rotation` is null when no
// rotation is coming up); nothing here knows a date or a set.

/** The rotation's day as the reader's calendar writes it. The wire value is date-only, so it is
 * read as a local day: no time zone may move it to the day before. */
export function formatRotationDate(raw: string, month: 'short' | 'long' = 'long'): string {
  const date = parseReleaseDate(raw)
  if (!date) return raw
  return date.toLocaleDateString(undefined, { year: 'numeric', month, day: 'numeric' })
}

/** "12 cards leave", "1 card leaves", with the copies named only where they say more. */
function cardsLeave(cards: number, copies?: number): string {
  const held = copies != null && copies !== cards ? ` (${plural(copies, 'copy', 'copies')})` : ''
  return `${plural(cards, 'card')}${held} ${cards === 1 ? 'leaves' : 'leave'} Standard`
}

/** The deck notice's headline: "12 cards (31 copies) leave Standard on January 29, 2027". */
export function rotationHeadline(rotation: DeckRotationSummary): string {
  return `${cardsLeave(rotation.cards, rotation.copies)} on ${formatRotationDate(rotation.rotates_on)}`
}

/** The compact form for a chip or badge: "12 cards leave Standard on Jan 29, 2027". */
export function rotationChipLabel(
  rotation: Pick<DeckRotationSummary, 'rotates_on' | 'cards'>,
): string {
  return `${cardsLeave(rotation.cards)} on ${formatRotationDate(rotation.rotates_on, 'short')}`
}

/** The deck's full rotation folded to the counts its header carries. */
export function summarizeDeckRotation(rotation: DeckRotation): DeckRotationSummary {
  return {
    rotates_on: rotation.rotates_on,
    cards: rotation.cards.length,
    copies: rotation.copies,
  }
}

/** "Bloomburrow and Duskmourn", "A, B, and C". */
export function rotationSetNames(sets: readonly { name: string }[]): string {
  const names = sets.map((set) => set.name)
  if (names.length <= 2) return names.join(' and ')
  return `${names.slice(0, -1).join(', ')}, and ${names[names.length - 1]}`
}

/** The collection banner's headline: "12 cards you own leave Standard on January 29, 2027". */
export function collectionRotationHeadline(rotation: CollectionRotation): string {
  const { unique_cards: n } = rotation
  const verb = n === 1 ? 'leaves' : 'leave'
  return `${plural(n, 'card')} you own ${verb} Standard on ${formatRotationDate(rotation.rotates_on)}`
}

/** The banner's figures: "31 copies worth $45.20 · 2 cards have no price". `value` is already
 * formatted in the reader's currency; null says nothing is priced, never that it is worth $0. */
export function collectionRotationFigures(
  rotation: CollectionRotation,
  value: string | null,
): string {
  const copies = plural(rotation.copies, 'copy', 'copies')
  if (value === null) return `${copies} · no prices yet`
  const unpriced = rotation.unpriced_cards
  const gap =
    unpriced > 0 ? ` · ${plural(unpriced, 'card')} ${unpriced === 1 ? 'has' : 'have'} no price` : ''
  return `${copies} worth ${value}${gap}`
}

/** The collection browse's URL key for its "leaving Standard" filter (`?leaving=standard`). */
export const LEAVING_QUERY_KEY = 'leaving'
export const LEAVING_STANDARD = 'standard'

/** The owner's collection browse, narrowed to the cards about to leave Standard. */
export function leavingStandardLocation(game: string) {
  return {
    path: `/collection/${game}/cards`,
    query: { [LEAVING_QUERY_KEY]: LEAVING_STANDARD },
  }
}
