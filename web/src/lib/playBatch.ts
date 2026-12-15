import type {
  PlayAction,
  PlayCardView,
  PlayPlacement,
  PlaySeatSnapshot,
  PlayZone,
} from '@/lib/api/play'
import type { PlaySelectZone } from '@/lib/playSelection'
import { isFaceDownExile } from '@/lib/playTable'
import { canAddCardCounter } from '@/lib/playCounters'

/**
 * Moving many cards at once, as socket frames — pure, so every flow can be asserted as the exact
 * list of frames it sends.
 *
 * The engine has three batch actions (`move_cards`, `tap_cards`, `counter_cards`) and one
 * compound (`redraw_hand`), each all-or-nothing, one version and one log line. The point of them
 * is the socket's per-connection bucket (20 frames/s, burst 40): a Wrath of God sent as one
 * `move_card` per creature is how a player gets a `4008` close in the middle of a board wipe. So
 * a batch is **one** frame, and a set larger than {@link MAX_BATCH_CARDS} — only a battlefield
 * swollen by tokens can get there — is a handful of frames, never one per card.
 */

/** The engine's `MAX_BATCH_CARDS` (its deck cap): the most ids one batch action may name. */
export const MAX_BATCH_CARDS = 400

/** Split `ids` into runs of at most {@link MAX_BATCH_CARDS}, in order. */
export function chunkIds(ids: number[], size = MAX_BATCH_CARDS): number[][] {
  const out: number[][] = []
  for (let i = 0; i < ids.length; i += size) out.push(ids.slice(i, i + size))
  return out
}

/**
 * Move `ids` to `zone` in as few frames as the cap allows.
 *
 * For an ordered zone the list is the moved block's final top-to-bottom order. Chunks placed on
 * top therefore go out **last chunk first** — each later frame lands above the one before, so
 * the first chunk has to be the last to arrive — while chunks placed on the bottom go out in
 * order. Either way the pile ends in the order given.
 */
export function moveCardsFrames(
  ids: number[],
  zone: PlayZone,
  placement: PlayPlacement | null = null,
  faceDown: boolean | null = null,
): PlayAction[] {
  const chunks = chunkIds(ids)
  if (placement !== 'bottom') chunks.reverse()
  return chunks.map((cards) => ({
    type: 'move_cards',
    cards,
    zone,
    placement,
    face_down: faceDown,
  }))
}

/**
 * Tap or untap a set: if **any** card is untapped the verb is "tap", otherwise "untap" — the
 * mixed-selection rule every desktop OS uses for a checkbox group. Only the cards whose state
 * actually changes are named, so the log says what happened, not what was already true.
 */
export function tapCardsFrames(cards: PlayCardView[]): PlayAction[] {
  const tapped = batchTapTarget(cards)
  const ids = cards.filter((card) => card.tapped !== tapped).map((card) => card.id)
  return chunkIds(ids).map((chunk) => ({ type: 'tap_cards', cards: chunk, tapped }))
}

/** Whether a batch tap on `cards` taps (true) or untaps (false). */
export function batchTapTarget(cards: PlayCardView[]): boolean {
  return cards.some((card) => !card.tapped)
}

/**
 * The zones a batch `counter_cards` takes — where the single-card menu offers counters too
 * (every public zone: a suspended card's time counters in exile, a graveyard card's).
 */
export const BATCH_COUNTER_ZONES: readonly PlaySelectZone[] = [
  'battlefield',
  'graveyard',
  'exile',
  'command',
]

/**
 * Whether a counter can ride this card at all: in a public zone, and never face down in exile
 * (the engine refuses a counter there for every seat — and one refused id refuses the batch).
 */
export function takesCounters(card: PlayCardView): boolean {
  return (BATCH_COUNTER_ZONES as readonly PlayZone[]).includes(card.zone) && !isFaceDownExile(card)
}

/**
 * Put (or take) `delta` counters called `name` on the set. Only cards that take counters at all
 * ({@link takesCounters}) are named, and taking names only the cards that carry one — a counter
 * never goes below zero, so the rest would be a no-op. Nothing that would change is no frame at
 * all, never an empty or all-no-op frame the engine refuses.
 */
export function counterCardsFrames(
  cards: PlayCardView[],
  name: string,
  delta: number,
): PlayAction[] {
  const ids = cards
    .filter(takesCounters)
    .filter((card) => delta > 0 || (card.counters[name] ?? 0) > 0)
    .map((card) => card.id)
  if (delta === 0) return []
  return chunkIds(ids).map((chunk) => ({ type: 'counter_cards', cards: chunk, name, delta }))
}

// ---- whole-zone verbs --------------------------------------------------------------------

/** Every "all of this zone" verb the table offers. */
export type PlayZoneVerbId =
  | 'graveyard_shuffle_into_library'
  | 'graveyard_to_library_bottom'
  | 'graveyard_to_exile'
  | 'hand_to_graveyard'
  | 'hand_to_library_bottom'
  | 'hand_redraw'
  | 'hand_wheel'
  | 'permanents_to_hand'
  | 'permanents_to_graveyard'
  | 'permanents_to_exile'
  | 'tokens_remove'

/** A whole-zone verb as the menu renders it and the confirm dialog words it. */
export interface PlayZoneVerb {
  id: PlayZoneVerbId
  /** The zone the verb empties — where its menu lives. */
  source: 'graveyard' | 'hand' | 'battlefield'
  label: string
  /**
   * What the confirm dialog says will happen: `{n}` is the count, `{s}` the plural ending —
   * read through {@link confirmText}, never directly.
   */
  confirm: string
}

/** The words for a whole-zone verb: one list, rendered by every menu that offers them. */
export const PLAY_ZONE_VERBS: readonly PlayZoneVerb[] = [
  {
    id: 'graveyard_shuffle_into_library',
    source: 'graveyard',
    label: 'Shuffle into library',
    confirm: 'Shuffle the {n} card{s} in your graveyard into your library.',
  },
  {
    id: 'graveyard_to_library_bottom',
    source: 'graveyard',
    label: 'Put on bottom of library',
    confirm: 'Put the {n} card{s} in your graveyard on the bottom of your library, in order.',
  },
  {
    id: 'graveyard_to_exile',
    source: 'graveyard',
    label: 'Exile graveyard',
    confirm: 'Exile the {n} card{s} in your graveyard.',
  },
  {
    id: 'hand_to_graveyard',
    source: 'hand',
    label: 'Discard hand',
    confirm: 'Put the {n} card{s} in your hand into your graveyard.',
  },
  {
    id: 'hand_to_library_bottom',
    source: 'hand',
    label: 'Hand to bottom of library',
    confirm: 'Put the {n} card{s} in your hand on the bottom of your library.',
  },
  {
    id: 'hand_redraw',
    source: 'hand',
    label: 'Shuffle hand in & redraw',
    confirm: 'Shuffle the {n} card{s} in your hand into your library, then draw that many.',
  },
  {
    id: 'hand_wheel',
    source: 'hand',
    label: 'Discard hand & draw 7',
    confirm: 'Put the {n} card{s} in your hand into your graveyard, then draw seven.',
  },
  {
    id: 'permanents_to_hand',
    source: 'battlefield',
    label: 'Return all to hand',
    confirm: 'Return your {n} permanent{s} to their owners’ hands. Tokens cease to exist.',
  },
  {
    id: 'permanents_to_graveyard',
    source: 'battlefield',
    label: 'Put all into graveyard',
    confirm: 'Put your {n} permanent{s} into their owners’ graveyards. Tokens cease to exist.',
  },
  {
    id: 'permanents_to_exile',
    source: 'battlefield',
    label: 'Exile all',
    confirm: 'Exile your {n} permanent{s}. Tokens cease to exist.',
  },
  {
    id: 'tokens_remove',
    source: 'battlefield',
    label: 'Remove all tokens',
    confirm: 'Remove your {n} token{s} from the battlefield.',
  },
]

/** A whole-zone verb's confirm sentence for `count` cards — "the 1 card", "the 3 cards". */
export function confirmText(verb: Pick<PlayZoneVerb, 'confirm'>, count: number): string {
  return verb.confirm
    .split('{n}')
    .join(String(count))
    .split('{s}')
    .join(count === 1 ? '' : 's')
}

/** The whole-zone verbs a zone's menu offers, in order. */
export function zoneVerbsFor(source: PlayZoneVerb['source']): PlayZoneVerb[] {
  return PLAY_ZONE_VERBS.filter((verb) => verb.source === source)
}

/** What a whole-zone verb reads: my seat, and a way to look a card up by id. */
export interface PlayZoneVerbContext {
  seat: PlaySeatSnapshot
  card: (id: number) => PlayCardView | undefined
}

/** How many cards hand a Wheel of Fortune draws. */
const WHEEL_DRAW = 7

/**
 * The cards a whole-zone verb moves, in the zone's stored order.
 *
 * The battlefield is read through each card's **controller** (a seat's battlefield list is what
 * it controls — a creature I borrowed is mine to wrath, and it goes to its owner's graveyard).
 * Tokens are judged off `def.is_token`; a face-down card shows no def to anyone but its
 * controller, and I am its controller, so mine always carry one.
 */
export function zoneVerbCards(id: PlayZoneVerbId, ctx: PlayZoneVerbContext): number[] {
  const { seat } = ctx
  switch (id) {
    case 'graveyard_shuffle_into_library':
    case 'graveyard_to_library_bottom':
    case 'graveyard_to_exile':
      return [...seat.graveyard]
    case 'hand_to_graveyard':
    case 'hand_to_library_bottom':
    case 'hand_redraw':
    case 'hand_wheel':
      return [...(seat.hand ?? [])]
    case 'permanents_to_hand':
    case 'permanents_to_graveyard':
    case 'permanents_to_exile':
      return [...seat.battlefield]
    case 'tokens_remove':
      return seat.battlefield.filter((cardId) => ctx.card(cardId)?.def?.is_token === true)
  }
}

/**
 * The exact frames a whole-zone verb sends, in the order they must go out. Empty when there is
 * nothing to move — except a redraw, which the engine allows on an empty hand (it is a shuffle)
 * but which the menu disables anyway, because "redraw zero" is never what anyone meant.
 *
 * Two verbs are two frames (`move_cards` then `shuffle`, `move_cards` then `draw`). They are sent
 * one after the other on the same socket, so they apply in order; if the server refuses the
 * second the table is left half done — the cards moved, not yet shuffled or drawn — which is
 * benign at a manual table: the player can see it and press Shuffle or Draw themselves.
 */
export function zoneVerbFrames(id: PlayZoneVerbId, ctx: PlayZoneVerbContext): PlayAction[] {
  const ids = zoneVerbCards(id, ctx)
  if (ids.length === 0) return []
  switch (id) {
    case 'graveyard_shuffle_into_library':
      return [...moveCardsFrames(ids, 'library', 'top'), { type: 'shuffle' }]
    case 'graveyard_to_library_bottom':
    case 'hand_to_library_bottom':
      return moveCardsFrames(ids, 'library', 'bottom')
    case 'graveyard_to_exile':
    case 'permanents_to_exile':
      return moveCardsFrames(ids, 'exile', 'top')
    case 'hand_to_graveyard':
    case 'permanents_to_graveyard':
    case 'tokens_remove':
      return moveCardsFrames(ids, 'graveyard', 'top')
    case 'hand_redraw':
      // One action: the engine shuffles and draws as many as the hand held.
      return [{ type: 'redraw_hand', n: null }]
    case 'hand_wheel':
      return [...moveCardsFrames(ids, 'graveyard', 'top'), { type: 'draw', n: WHEEL_DRAW }]
    case 'permanents_to_hand':
      return moveCardsFrames(ids, 'hand')
  }
}

// ---- the selection's menu ----------------------------------------------------------------

/** What a multi-selection's menu can do. */
export type PlayBatchActionId =
  | 'tap'
  | 'untap'
  | 'plus_one'
  | 'minus_one'
  | 'counter_add'
  | 'counter_remove'
  | 'play'
  | 'to_hand'
  | 'to_library_top'
  | 'to_library_bottom'
  | 'to_graveyard'
  | 'to_exile'
  | 'to_exile_face_down'
  | 'to_command'

export interface PlayBatchAction {
  id: PlayBatchActionId
  label: string
  group: 'state' | 'counters' | 'move'
  /** A move that deletes tokens (any token in a battlefield selection leaving it). */
  destructive?: boolean
}

/**
 * The entries a selection living in `zone` may offer — the single-card menu's vocabulary for
 * that zone (`menuActionsFor`), minus everything that only makes sense one card at a time
 * (transform, attach, clone, reveal, face down).
 */
export function batchActionsFor(
  zone: PlaySelectZone,
  cards: PlayCardView[],
  format: string,
): PlayBatchAction[] {
  const out: PlayBatchAction[] = []
  const anyToken = cards.some((card) => card.def?.is_token)
  if (zone === 'battlefield') {
    out.push(
      batchTapTarget(cards)
        ? { id: 'tap', label: 'Tap', group: 'state' }
        : { id: 'untap', label: 'Untap', group: 'state' },
    )
    // The engine refuses the whole batch when any one card can't take a new name (it carries
    // `MAX_CARD_COUNTERS` others), so a preset is offered only while every card can take it.
    if (cards.every((card) => canAddCardCounter(card, '+1/+1'))) {
      out.push({ id: 'plus_one', label: 'Add +1/+1', group: 'counters' })
    }
    if (cards.every((card) => canAddCardCounter(card, '-1/-1'))) {
      out.push({ id: 'minus_one', label: 'Add −1/−1', group: 'counters' })
    }
  } else {
    out.push({ id: 'play', label: zone === 'command' ? 'Cast' : 'Play', group: 'state' })
  }
  // The free-named counters, wherever the single-card menu offers them — and only while some
  // selected card can carry one (a selection of face-down exiled cards can't). A new name is
  // offered only while every card it would go on is under its cap, as the single-card menu
  // does: the name is typed after the choice, so the bar can't tell whether a card at its cap
  // already carries it (the engine's whole-batch refusal stays the backstop).
  const counted = cards.filter(takesCounters)
  if (counted.length > 0) {
    if (counted.every((card) => canAddCardCounter(card))) {
      out.push({ id: 'counter_add', label: 'Add a counter…', group: 'counters' })
    }
    if (cards.some((card) => takesCounters(card) && counterChipsAny(card))) {
      out.push({ id: 'counter_remove', label: 'Remove a counter…', group: 'counters' })
    }
  }
  const moves: { id: PlayBatchActionId; label: string; from: PlaySelectZone[] }[] = [
    { id: 'to_hand', label: 'To hand', from: ['battlefield', 'graveyard', 'exile', 'command'] },
    {
      id: 'to_library_top',
      label: 'To top of library',
      from: ['battlefield', 'hand', 'graveyard', 'exile', 'command'],
    },
    {
      id: 'to_library_bottom',
      label: 'To bottom of library',
      from: ['battlefield', 'hand', 'graveyard', 'exile', 'command'],
    },
    {
      id: 'to_graveyard',
      label: 'To graveyard',
      from: ['battlefield', 'hand', 'exile', 'command'],
    },
    { id: 'to_exile', label: 'To exile', from: ['battlefield', 'hand', 'graveyard', 'command'] },
    // `move_cards`' `face_down` into exile: each card face down, only me allowed to look — the
    // single menu's "Exile face down", from the same three zones.
    {
      id: 'to_exile_face_down',
      label: 'Exile face down',
      from: ['battlefield', 'hand', 'graveyard'],
    },
    {
      id: 'to_command',
      label: 'To command zone',
      from: ['battlefield', 'hand', 'graveyard', 'exile'],
    },
  ]
  for (const move of moves) {
    if (!move.from.includes(zone)) continue
    if (move.id === 'to_command' && format !== 'commander') continue
    out.push({
      id: move.id,
      label: move.label,
      group: 'move',
      destructive: zone === 'battlefield' && anyToken,
    })
  }
  return out
}

/** Whether a card carries any counter at all (so "Remove a counter…" can change something). */
function counterChipsAny(card: PlayCardView): boolean {
  return Object.values(card.counters).some((value) => value > 0)
}

/** Where a batch move goes: the destination zone and, for an ordered one, which end. */
export function batchMoveTarget(
  id: PlayBatchActionId,
): { zone: PlayZone; placement: PlayPlacement | null; faceDown?: true } | null {
  switch (id) {
    case 'play':
      return { zone: 'battlefield', placement: null }
    case 'to_hand':
      return { zone: 'hand', placement: null }
    case 'to_library_top':
      return { zone: 'library', placement: 'top' }
    case 'to_library_bottom':
      return { zone: 'library', placement: 'bottom' }
    case 'to_graveyard':
      return { zone: 'graveyard', placement: 'top' }
    case 'to_exile':
      return { zone: 'exile', placement: 'top' }
    case 'to_exile_face_down':
      return { zone: 'exile', placement: 'top', faceDown: true }
    case 'to_command':
      return { zone: 'command', placement: null }
    default:
      return null
  }
}
