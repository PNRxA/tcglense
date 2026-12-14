import type { PlayAction, PlayCardView, PlaySeatSnapshot } from '@/lib/api/play'

/**
 * Who can see which hand cards — the client half of the table's reveal and show-to-one-player
 * rules, as pure functions.
 *
 * The **server decides visibility** (`view.rs`): another seat's `hand` arrives as just the ids
 * this viewer may see — the ones revealed to the whole table plus the ones shown to this viewer
 * alone — and a card that stops being visible leaves through the patch's `removed`. So nothing
 * here filters for privacy; it only reads what was sent and words it honestly:
 *
 * - `revealed` is public: every seat and every spectator sees it.
 * - `shown_to` is private: on my own cards it lists every seat I'm showing the card to; on
 *   anyone else's it is `[me]` when the card is shown to me, else empty.
 *
 * Showing lasts per card — until it leaves the hand or is taken back — and never covers a card
 * drawn later, which is why every hand-level label below speaks of the hand *as it is now*.
 */

/** A seat a hand can be shown to, as a menu names it. */
export interface PlayShareTarget {
  id: number
  name: string
}

/** How one hand card is visible to a viewer who does not own it. */
export type PlayHandVisibility = 'revealed' | 'shown'

/** The honest small print on every hand-level show/reveal: it is a moment, not a standing rule. */
export const PLAY_SHOW_HAND_HINT = 'Shows the cards in your hand now — not cards you draw later.'

/**
 * The seats a card is privately shown to — the one read of `shown_to` on the client. An older
 * server (a split rollout) sends no `shown_to` at all; that is "shown to nobody", not a crash.
 */
export function shownTo(card: { shown_to?: PlayCardView['shown_to'] | null }): number[] {
  return card.shown_to ?? []
}

/**
 * The hand cards of `seat` this viewer has been sent, in hand order.
 *
 * Read off `seat.hand` (the server's per-viewer list) and resolved through the card map; an id
 * whose card is missing, or whose card has already moved on to another zone in the same patch,
 * is skipped rather than drawn as a hand card.
 */
export function visibleHandCards(
  seat: Pick<PlaySeatSnapshot, 'hand'>,
  cardOf: (id: number) => PlayCardView | undefined,
): PlayCardView[] {
  const out: PlayCardView[] = []
  for (const id of seat.hand ?? []) {
    const card = cardOf(id)
    if (card && card.zone === 'hand') out.push(card)
  }
  return out
}

/**
 * Why a viewer can see someone else's hand card: revealed to the table, or shown to them alone.
 * `null` for a card that is neither (it should not have been sent; nothing is drawn for it).
 */
export function handVisibility(
  card: Pick<PlayCardView, 'revealed' | 'shown_to'>,
  viewerSeat: number | null,
): PlayHandVisibility | null {
  if (card.revealed) return 'revealed'
  if (viewerSeat !== null && shownTo(card).includes(viewerSeat)) return 'shown'
  return null
}

/** Whether any card of my hand is revealed to the table — what flips "Reveal" to "Hide". */
export function handIsRevealed(cards: Pick<PlayCardView, 'revealed'>[]): boolean {
  return cards.some((card) => card.revealed)
}

/** Every seat at least one of these cards is privately shown to, first-shown first. */
export function shownSeats(cards: Pick<PlayCardView, 'shown_to'>[]): number[] {
  const out: number[] = []
  for (const card of cards) {
    for (const seat of shownTo(card)) if (!out.includes(seat)) out.push(seat)
  }
  return out
}

/** Every other seat at the table, in seat order — whom a hand can be shown to. */
export function shareTargets(
  seats: Pick<PlaySeatSnapshot, 'id' | 'name'>[],
  mySeatId: number | null,
): PlayShareTarget[] {
  if (mySeatId === null) return []
  return seats.filter((seat) => seat.id !== mySeatId).map(({ id, name }) => ({ id, name }))
}

/** A seat's name for a label, or a stand-in for a seat that has since left. */
export function seatName(seats: Pick<PlaySeatSnapshot, 'id' | 'name'>[], id: number): string {
  return seats.find((seat) => seat.id === id)?.name ?? 'a player who left'
}

/** "Shown to Alice, Bob" — the marker's accessible label on one of my hand cards. */
export function shownToLabel(
  shownTo: number[],
  seats: Pick<PlaySeatSnapshot, 'id' | 'name'>[],
): string {
  return `Shown to ${shownTo.map((id) => seatName(seats, id)).join(', ')}`
}

/** One entry of the hand-level menu. */
export type PlayHandMenuItem =
  | { kind: 'reveal_hand' | 'hide_hand'; label: string }
  | { kind: 'show_hand' | 'unshow_hand'; seat: number; label: string }

/**
 * What the hand menu offers, given my hand as it is and the seats around me.
 *
 * - **Reveal / hide**: "Reveal hand" while some card of a non-empty hand is not revealed yet
 *   (the server refuses revealing a hand that is all revealed already as a no-op — a card drawn
 *   since is what makes it a change again), and "Hide hand" whenever any card is revealed (the
 *   server refuses a hide with nothing revealed) — so a partly revealed hand offers both, and an
 *   empty hand neither.
 * - **Show to one player**: one entry per other seat that some hand card is not shown to yet
 *   (the server refuses a show that would change nothing; with nothing in hand, nothing to
 *   show).
 * - **Stop showing**: one entry per seat that currently sees any of my hand privately — offered
 *   even on a hand that has emptied, though in practice the server drops a show as the card
 *   leaves, so that list empties with it.
 */
export function handMenuItems(
  hand: Pick<PlayCardView, 'revealed' | 'shown_to'>[],
  targets: PlayShareTarget[],
  seats: Pick<PlaySeatSnapshot, 'id' | 'name'>[],
): PlayHandMenuItem[] {
  const out: PlayHandMenuItem[] = []
  if (hand.some((card) => !card.revealed)) {
    out.push({ kind: 'reveal_hand', label: 'Reveal hand' })
  }
  if (handIsRevealed(hand)) out.push({ kind: 'hide_hand', label: 'Hide hand' })
  for (const target of targets) {
    if (!hand.some((card) => !shownTo(card).includes(target.id))) continue
    out.push({ kind: 'show_hand', seat: target.id, label: `Show hand to ${target.name}` })
  }
  for (const seat of shownSeats(hand)) {
    out.push({ kind: 'unshow_hand', seat, label: `Stop showing to ${seatName(seats, seat)}` })
  }
  return out
}

/** The one action a hand-menu entry sends. */
export function handMenuAction(item: PlayHandMenuItem): PlayAction {
  switch (item.kind) {
    case 'reveal_hand':
      return { type: 'reveal_hand', revealed: true }
    case 'hide_hand':
      return { type: 'reveal_hand', revealed: false }
    case 'show_hand':
      return { type: 'show_hand', seat: item.seat, cards: null, shown: true }
    case 'unshow_hand':
      return { type: 'show_hand', seat: item.seat, cards: null, shown: false }
  }
}
