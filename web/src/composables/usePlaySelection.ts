import { computed, onScopeDispose, ref, shallowRef, watch, type ComputedRef, type Ref } from 'vue'
import type { usePlayRoomStore } from '@/stores/playRoom'
import type { PlayAction, PlayCardView, PlayPlacement, PlayZone } from '@/lib/api/play'
import {
  PLAY_COUNTER_NAME_MAX,
  exceedsDragThreshold,
  pointToFraction,
  type PlayPoint,
} from '@/lib/playTable'
import {
  marqueeHits,
  marqueeRect,
  selectableZone,
  type PlayFractionRect,
  type PlayMarqueeItem,
  type PlaySelectZone,
} from '@/lib/playSelection'
import {
  batchActionsFor,
  batchMoveTarget,
  counterCardsFrames,
  moveCardsFrames,
  tapCardsFrames,
  zoneVerbCards,
  zoneVerbFrames,
  type PlayBatchAction,
  type PlayBatchActionId,
  type PlayZoneVerbId,
} from '@/lib/playBatch'
import { MAX_COUNTER_NAME, counterNameFits } from '@/lib/playCounters'

/**
 * Multi-select on the play table, and every verb that acts on many cards at once.
 *
 * Created once by `usePlayTable` and exposed on the table's context as `selection`. Three rules
 * shape it:
 *
 * 1. **A selection lives in one zone of mine.** Battlefield cards I control, or cards in my own
 *    hand / graveyard / exile / command zone — never a library card, never someone else's card,
 *    and a spectator selects nothing. Selecting in another zone *replaces* the selection, so
 *    every verb on offer makes sense for every card in it.
 * 2. **The effective selection is derived, never maintained.** The raw list of ids is only a
 *    wish; {@link PlaySelection.cards} filters it against the live store on every read, so a
 *    card that left the zone, changed controller or was deleted by a patch simply stops being
 *    selected — no bookkeeping to forget in some patch handler.
 * 3. **One frame per verb.** A selection moves with one `move_cards`, taps with one `tap_cards`,
 *    counts with one `counter_cards` (chunked only past the engine's cap) — the socket's bucket
 *    is 20 frames a second, and a board wipe is forty cards.
 *
 * The single-card table is untouched: a plain click still taps/selects one card exactly as it
 * always did. A multi-selection only takes over the verbs once it is {@link PlaySelection.active}
 * — two or more cards, or one in touch "select mode".
 */

type PlayRoomStore = ReturnType<typeof usePlayRoomStore>

export interface PlaySelection {
  /** The zone the selection lives in, while it has any cards. */
  zone: ComputedRef<PlaySelectZone | null>
  /** The selected cards that are still selectable, in the order they were picked. */
  cards: ComputedRef<PlayCardView[]>
  /** True when the verbs act on the selection rather than on one card. */
  active: ComputedRef<boolean>
  /** Touch's select mode: taps toggle cards instead of tapping them. */
  touchMode: Ref<boolean>
  /** Whether the selection bar is showing. */
  showBar: ComputedRef<boolean>
  /** The drag rectangle being drawn on my battlefield, in board fractions. */
  marquee: Ref<PlayFractionRect | null>
  /** The selection's menu entries. */
  actions: ComputedRef<PlayBatchAction[]>
  has: (id: number) => boolean
  canSelect: (card: PlayCardView) => boolean
  toggle: (card: PlayCardView) => void
  /** Enter touch select mode, optionally with a first card picked. */
  startSelecting: (card?: PlayCardView | null) => void
  /**
   * Clear the selection (the single-card `selectedId` too) and leave select mode. Answers
   * whether there was anything to clear.
   */
  clear: () => boolean
  /** Run one of the selection's menu entries, then clear it. */
  run: (id: PlayBatchActionId) => void
  /** Move the whole selection (a drop on a zone). */
  moveTo: (zone: PlayZone, placement?: PlayPlacement | null, faceDown?: boolean) => void
  /** Tap or untap the whole battlefield selection (any untapped → tap all). */
  tapAll: () => void
  /** Run a whole-zone verb ("Discard hand", "Exile graveyard" …). */
  runZoneVerb: (id: PlayZoneVerbId) => void
  /** How many cards a whole-zone verb would move right now. */
  zoneVerbCount: (id: PlayZoneVerbId) => number
  /** Begin a marquee on my battlefield (a mouse press on empty board). */
  startMarquee: (event: PointerEvent, board: HTMLElement, items: () => PlayMarqueeItem[]) => void
}

/**
 * Ask for a counter name, clamped to what the engine accepts.
 *
 * Past `PLAY_COUNTER_NAME_MAX` the engine refuses the action rather than truncating it, so clamp
 * here; `trimEnd` because a cut mid-phrase leaves a trailing space, and "poison " is a second
 * counter as far as the map on the card is concerned.
 */
export function promptCounterName(question = 'Counter name'): string | null {
  const answer = window.prompt(question, 'charge')?.trim()
  if (!answer) return null
  // By characters, as the engine counts them — never half an emoji's surrogate pair.
  const name = [...answer].slice(0, PLAY_COUNTER_NAME_MAX).join('').trimEnd()
  return name || null
}

/**
 * Ask for a counter name to put **new** on cards: {@link promptCounterName}, then the engine's
 * `counter_name_fits` ({@link counterNameFits} — at most 48 bytes, no control character; the
 * name is sent as typed, its case kept). A name it would refuse sends nothing and says why
 * through the table's refusal banner (`invalid_counter_name`), as a server refusal would.
 */
export function promptNewCounterName(
  store: PlayRoomStore,
  question = 'Counter name',
): string | null {
  const name = promptCounterName(question)
  if (name === null || counterNameFits(name)) return name
  store.showError({
    id: null,
    code: 'invalid_counter_name',
    message:
      `A counter name is at most ${MAX_COUNTER_NAME} characters (fewer for emoji), ` +
      'with no control characters',
  })
  return null
}

/**
 * @param selectedId the table's single-card selection (the hand action bar's card). Clearing a
 *   multi-selection clears it too, so a card clicked long ago never seeds a later shift-click.
 */
export function usePlaySelection(
  store: PlayRoomStore,
  canAct: Ref<boolean>,
  selectedId: Ref<number | null>,
): PlaySelection {
  const rawZone = ref<PlaySelectZone | null>(null)
  const rawIds = shallowRef<number[]>([])
  const touchMode = ref(false)
  const marquee = ref<PlayFractionRect | null>(null)

  function zoneOf(card: PlayCardView): PlaySelectZone | null {
    return selectableZone(card, store.mySeatId)
  }

  function canSelect(card: PlayCardView): boolean {
    return canAct.value && zoneOf(card) !== null
  }

  const cards = computed<PlayCardView[]>(() => {
    const zone = rawZone.value
    if (!zone || !canAct.value) return []
    const out: PlayCardView[] = []
    for (const id of rawIds.value) {
      const card = store.card(id)
      if (card && zoneOf(card) === zone) out.push(card)
    }
    return out
  })

  let writing = false
  // A card that drops out is gone for good: the wish list is pruned to what survived, so a
  // creature that died and is later reanimated does not silently rejoin the selection.
  watch(
    cards,
    (now) => {
      // `set` writes the zone and the ids one after the other; mid-write is not a drop-out.
      if (writing || now.length >= rawIds.value.length) return
      rawIds.value = now.map((card) => card.id)
      if (now.length === 0) rawZone.value = null
    },
    { flush: 'sync' },
  )

  const zone = computed(() => (cards.value.length > 0 ? rawZone.value : null))
  const selectedIds = computed(() => new Set(cards.value.map((card) => card.id)))
  const active = computed(
    () => cards.value.length >= 2 || (touchMode.value && cards.value.length >= 1),
  )
  const showBar = computed(() => canAct.value && (touchMode.value || active.value))

  const actions = computed(() => {
    const current = zone.value
    return current ? batchActionsFor(current, cards.value, store.format) : []
  })

  function has(id: number): boolean {
    return selectedIds.value.has(id)
  }

  function set(next: PlaySelectZone | null, ids: number[]) {
    writing = true
    try {
      rawZone.value = next
      rawIds.value = ids
    } finally {
      writing = false
    }
  }

  function toggle(card: PlayCardView) {
    const target = zoneOf(card)
    if (!target || !canAct.value) return
    // Another zone replaces the selection: a hand card and a permanent share no verbs.
    if (zone.value !== target) {
      set(target, [card.id])
      return
    }
    const current = cards.value.map((entry) => entry.id)
    set(
      target,
      current.includes(card.id) ? current.filter((id) => id !== card.id) : [...current, card.id],
    )
  }

  function startSelecting(card: PlayCardView | null = null) {
    if (!canAct.value) return
    touchMode.value = true
    if (card && !has(card.id)) toggle(card)
  }

  function clear(): boolean {
    const had = rawIds.value.length > 0 || touchMode.value || selectedId.value !== null
    set(null, [])
    touchMode.value = false
    selectedId.value = null
    return had
  }

  /** Send frames in order; stop at the first one the socket would not take (offline). */
  function sendAll(frames: PlayAction[]): number[] {
    const sent: number[] = []
    for (const frame of frames) {
      const id = store.send(frame)
      if (id === null) break
      sent.push(id)
    }
    return sent
  }

  /**
   * The last batch move, so a refusal can put the selection back. A move clears the selection
   * at once (the cards are on their way); if the engine refuses the frame — all or nothing, so
   * nothing moved — the refusal shows in the table's banner like any other, and the selection
   * comes back as it was so the player can fix one card and try again.
   */
  let lastMove: { zone: PlaySelectZone; ids: number[]; actions: number[] } | null = null
  watch(
    () => store.lastError,
    (error) => {
      const move = lastMove
      if (!error || error.id === null || !move || !move.actions.includes(error.id)) return
      lastMove = null
      // Only the ids still alive and still in that zone: a card re-minted since (the server
      // hands out a fresh id — the old one arrives as `removed`) is gone, never held dead.
      const alive = move.ids.filter((id) => {
        const card = store.card(id)
        return card !== undefined && zoneOf(card) === move.zone
      })
      if (rawIds.value.length === 0 && alive.length > 0) set(move.zone, alive)
    },
    { flush: 'sync' },
  )

  function moveTo(zoneTo: PlayZone, placement: PlayPlacement | null = null, faceDown = false) {
    if (!canAct.value) return
    const ids = cards.value.map((card) => card.id)
    if (ids.length === 0) return
    const from = zone.value
    // No positions: battlefield arrivals are laid out by the server, one after another.
    const actions = sendAll(moveCardsFrames(ids, zoneTo, placement, faceDown ? true : null))
    clear()
    lastMove = from ? { zone: from, ids, actions } : null
  }

  function tapAll() {
    if (!canAct.value || zone.value !== 'battlefield') return
    sendAll(tapCardsFrames(cards.value))
  }

  function counters(name: string, delta: number) {
    sendAll(counterCardsFrames(cards.value, name, delta))
  }

  function run(id: PlayBatchActionId) {
    if (!canAct.value || cards.value.length === 0) return
    switch (id) {
      case 'tap':
      case 'untap':
        // The state verbs leave the selection in place: tapping six lands and then moving the
        // same six somewhere is one gesture's worth of intent.
        tapAll()
        return
      case 'plus_one':
        counters('+1/+1', 1)
        return
      case 'minus_one':
        counters('-1/-1', 1)
        return
      case 'counter_add':
      case 'counter_remove': {
        // A new name is held to the engine's bounds; removing one only needs it found (a name
        // a card already carries always moves). The bar offers a new name only while every
        // card is under its cap of names (`batchActionsFor`); should one fill up meanwhile, the
        // engine refuses the whole batch, and its message says why.
        const name =
          id === 'counter_add'
            ? promptNewCounterName(store, 'Counter name')
            : promptCounterName('Remove which counter?')
        if (name) counters(name, id === 'counter_add' ? 1 : -1)
        return
      }
    }
    const target = batchMoveTarget(id)
    if (target) moveTo(target.zone, target.placement, target.faceDown === true)
  }

  function zoneVerbContext() {
    const seat = store.mySeat
    return seat ? { seat, card: (cardId: number) => store.card(cardId) } : null
  }

  function zoneVerbCount(id: PlayZoneVerbId): number {
    const ctx = zoneVerbContext()
    return ctx ? zoneVerbCards(id, ctx).length : 0
  }

  function runZoneVerb(id: PlayZoneVerbId) {
    const ctx = zoneVerbContext()
    if (!canAct.value || !ctx) return
    sendAll(zoneVerbFrames(id, ctx))
    clear()
  }

  // ---- the marquee -----------------------------------------------------------------------

  let marqueeState: {
    board: HTMLElement
    origin: PlayPoint
    originX: number
    originY: number
    moved: boolean
    additive: boolean
    items: () => PlayMarqueeItem[]
  } | null = null

  function marqueePoint(event: PointerEvent): PlayPoint | null {
    if (!marqueeState) return null
    return pointToFraction(marqueeState.board.getBoundingClientRect(), event.clientX, event.clientY)
  }

  function onMarqueeMove(event: PointerEvent) {
    const state = marqueeState
    const point = marqueePoint(event)
    if (!state || !point) return
    state.moved ||= exceedsDragThreshold(
      event.clientX - state.originX,
      event.clientY - state.originY,
    )
    if (state.moved) marquee.value = marqueeRect(state.origin, point)
  }

  function onMarqueeUp(event: PointerEvent) {
    const state = marqueeState
    const point = marqueePoint(event)
    endMarquee()
    if (!state || !point) return
    if (!state.moved) {
      // A click on empty board: the desktop idiom for "select nothing".
      clear()
      return
    }
    const hits = marqueeHits(state.items(), marqueeRect(state.origin, point))
    const additive = state.additive && zone.value === 'battlefield'
    const base = additive ? cards.value.map((card) => card.id) : []
    const next = [...base, ...hits.filter((id) => !base.includes(id))]
    set(next.length > 0 ? 'battlefield' : null, next)
  }

  function endMarquee() {
    marqueeState = null
    marquee.value = null
    window.removeEventListener('pointermove', onMarqueeMove)
    window.removeEventListener('pointerup', onMarqueeUp)
    window.removeEventListener('pointercancel', endMarquee)
  }

  function startMarquee(event: PointerEvent, board: HTMLElement, items: () => PlayMarqueeItem[]) {
    // Mouse only: on touch a drag across the board is a finger resting on the table, and
    // touch has select mode instead.
    if (event.button !== 0 || event.pointerType !== 'mouse' || !canAct.value) return
    endMarquee()
    const rect = board.getBoundingClientRect()
    marqueeState = {
      board,
      origin: pointToFraction(rect, event.clientX, event.clientY),
      originX: event.clientX,
      originY: event.clientY,
      moved: false,
      additive: event.shiftKey || event.ctrlKey || event.metaKey,
      // Only what I may select: my board is all mine, but the rule has one home.
      items: () =>
        items().filter((item) => {
          const card = store.card(item.id)
          return card !== undefined && zoneOf(card) === 'battlefield'
        }),
    }
    window.addEventListener('pointermove', onMarqueeMove)
    window.addEventListener('pointerup', onMarqueeUp)
    window.addEventListener('pointercancel', endMarquee)
  }

  onScopeDispose(endMarquee)

  return {
    zone,
    cards,
    active,
    touchMode,
    showBar,
    marquee,
    actions,
    has,
    canSelect,
    toggle,
    startSelecting,
    clear,
    run,
    moveTo,
    tapAll,
    runZoneVerb,
    zoneVerbCount,
    startMarquee,
  }
}
