import { computed, watch, type ComputedRef, type Ref } from 'vue'
import type { usePlayRoomStore } from '@/stores/playRoom'
import { PLAY_LIBRARY_COUNT_MAX, parseCount, parseFromTop, parseStrictCount } from '@/lib/playTable'
import type { PlayViewerState } from '@/composables/usePlayTable'
import type { PlayAction, PlayCardView, PlayPlacement } from '@/lib/api/play'

/** Which end of the library a no-look move takes from (the wire's `PlayLibraryEnd`). */
type LibraryEnd = NonNullable<Extract<PlayAction, { type: 'move_from_library' }>['from']>

/**
 * The table's library verbs — the slice of the engine that is about *my library*.
 *
 * Split out of `usePlayTable` because the library is the one zone with a vocabulary of its
 * own: a manual Magic table has to let a player do everything a card asks of their library
 * **without seeing a hidden card** (mill, exile from the top — face up, or one face down —
 * manifest/cloak, the bottom card, revealing the top in place, Future Sight's standing
 * reveal), and those verbs are prompts and payloads with nothing to do with pointers or
 * previews.
 *
 * Every verb is gated on `canAct`, like the rest of the engine (and `send` gates again); only
 * opening the revealed-top viewer is not — looking through a pile is for everyone.
 */
export interface PlayLibraryApi {
  /** My library's revealed top (`library_top`), top first — what every viewer can see. */
  myLibraryTop: ComputedRef<PlayCardView[]>
  /** Whether my seat plays with the top card of its library revealed (the server's flag). */
  myKeepsTopRevealed: ComputedRef<boolean>
  /**
   * Whether a one-shot `reveal_top` can be showing on my library — the only time "stop
   * revealing" (`reveal_top { n: 0 }`) is anything but refused.
   */
  canStopRevealing: ComputedRef<boolean>
  lookTop: () => void
  searchLibrary: () => void
  /** Mill N: the top N, unseen, into my graveyard. */
  mill: () => void
  /** Exile the top N, unseen. */
  exileTop: () => void
  /**
   * The top card into my exile face down, unseen — by me too: it lands with `visible_to: null`
   * (nobody may look), the hideaway-without-looking / Bomat Courier shape.
   */
  exileTopFaceDown: () => void
  /** Manifest / cloak: the top card onto my battlefield face down, unseen. */
  playTopFaceDown: () => void
  /** The bottom card of my library into my graveyard. */
  bottomToGraveyard: () => void
  /** The bottom card of my library into my hand. */
  drawFromBottom: () => void
  /** Reveal the top N to the table, in place. */
  revealTop: () => void
  /** End a one-shot reveal of the top. */
  stopRevealing: () => void
  /** The standing "play with the top card of your library revealed". */
  keepTopRevealed: (on: boolean) => void
  /**
   * Ask where in a library a card should go, as an N-th-from-the-top placement — the one
   * prompt behind every "N-th from the top…" control. Null when the answer isn't a position.
   */
  askFromTop: () => PlayPlacement | null
  /** Open the viewer on a seat's revealed library top. */
  openRevealedTop: (seatId: number) => void
}

export interface PlayLibraryDeps {
  store: ReturnType<typeof usePlayRoomStore>
  canAct: ComputedRef<boolean>
  send: (action: PlayAction) => void
  /** The zone viewer's state, so a revealed-top view can close itself when it empties. */
  viewer: Ref<PlayViewerState | null>
}

/**
 * How many cards to look at? Clamped: a look is private and changes nothing, so "0" sensibly
 * means one and "50" the most the engine allows.
 */
function askLookCount(question: string): number | null {
  return parseCount(window.prompt(question, '1'), 1, PLAY_LIBRARY_COUNT_MAX)
}

/**
 * Prompt for a count in `min..=max`, strictly ({@link parseStrictCount}): a cancel sends
 * nothing in silence, any other answer outside the range sends nothing and says why through
 * the table's refusal banner (`invalid_count`). Shared by every verb that moves cards in front
 * of the table — the library's mill / exile / reveal, a random discard / exile, a mulligan.
 */
export function askStrictCount(
  store: ReturnType<typeof usePlayRoomStore>,
  question: string,
  initial: string,
  min: number,
  max: number,
): number | null {
  const raw = window.prompt(question, initial)
  if (raw === null) return null
  const n = parseStrictCount(raw, min, max)
  if (n === null) {
    store.showError({
      id: null,
      code: 'invalid_count',
      message: `Enter a number from ${min} to ${max}`,
    })
  }
  return n
}

export function usePlayLibrary({ store, canAct, send, viewer }: PlayLibraryDeps): PlayLibraryApi {
  const myLibraryTop = computed(() =>
    store.mySeatId === null ? [] : store.cardsIn(store.mySeatId, 'library'),
  )
  const myKeepsTopRevealed = computed(() => store.mySeat?.keeps_top_revealed === true)
  // `library_top` is the union of a one-shot reveal and the standing rule's one card. With the
  // standing rule on, a single shown card is the rule's own (or a one-shot of exactly one card,
  // which looks identical and which ending would change nothing anyone sees) — so offering
  // "stop revealing" there would only ever be refused ("nothing is revealed") or do nothing
  // visible. More than one card on top means a one-shot reveal is certainly showing.
  const canStopRevealing = computed(() => {
    const shown = myLibraryTop.value.length
    return shown > 0 && (!myKeepsTopRevealed.value || shown > 1)
  })

  /**
   * How many cards for a public, irreversible move (mill, exile, reveal)? Strict: anything
   * but 1..=30 sends nothing, and an answer that isn't a cancel says why through the table's
   * ordinary refusal banner (`store.showError`, the path a server refusal takes), rather than
   * moving a clamped number of cards nobody asked for.
   */
  function askMoveCount(question: string): number | null {
    return askStrictCount(store, question, '1', 1, PLAY_LIBRARY_COUNT_MAX)
  }

  function moveFromLibrary(
    n: number,
    zone: 'graveyard' | 'exile' | 'battlefield' | 'hand',
    from: LibraryEnd,
    faceDown = false,
  ) {
    if (!canAct.value) return
    send({ type: 'move_from_library', n, zone, from, face_down: faceDown })
  }

  function lookTop() {
    if (!canAct.value) return
    const n = askLookCount('Look at how many cards?')
    if (n === null) return
    send({ type: 'look_top', n })
  }

  function searchLibrary() {
    if (!canAct.value) return
    send({ type: 'search_library' })
  }

  function mill() {
    if (!canAct.value) return
    const n = askMoveCount('Mill how many cards?')
    if (n !== null) moveFromLibrary(n, 'graveyard', 'top')
  }

  function exileTop() {
    if (!canAct.value) return
    const n = askMoveCount('Exile how many cards from the top?')
    if (n !== null) moveFromLibrary(n, 'exile', 'top')
  }

  function exileTopFaceDown() {
    moveFromLibrary(1, 'exile', 'top', true)
  }

  function playTopFaceDown() {
    moveFromLibrary(1, 'battlefield', 'top', true)
  }

  function bottomToGraveyard() {
    moveFromLibrary(1, 'graveyard', 'bottom')
  }

  function drawFromBottom() {
    moveFromLibrary(1, 'hand', 'bottom')
  }

  function revealTop() {
    if (!canAct.value) return
    const n = askMoveCount('Reveal how many cards from the top?')
    if (n === null) return
    send({ type: 'reveal_top', n })
  }

  function stopRevealing() {
    if (!canAct.value) return
    send({ type: 'reveal_top', n: 0 })
  }

  function keepTopRevealed(on: boolean) {
    if (!canAct.value) return
    send({ type: 'keep_top_revealed', on })
  }

  function askFromTop(): PlayPlacement | null {
    // A placement is only ever asked for to send a move: nothing to ask a seat that can't act.
    if (!canAct.value) return null
    const n = parseFromTop(
      window.prompt('Put it how many cards from the top? (1 = on top, 2 = second…)', '2'),
    )
    return n === null ? null : { from_top: n }
  }

  function openRevealedTop(seatId: number) {
    viewer.value = { kind: 'zone', seatId, zone: 'library' }
  }

  // A revealed top is shown only as long as the server says so: a draw, a shuffle or a
  // "stop revealing" takes the cards out of everyone's map (`patch.removed`) and shrinks the
  // seat's `library_top`. A viewer left open on them would be a dialog about nothing — close it.
  watch(
    () => {
      const current = viewer.value
      if (!current || current.kind !== 'zone' || current.zone !== 'library') return null
      return store.cardsIn(current.seatId, 'library').length
    },
    (count) => {
      if (count === 0) viewer.value = null
    },
  )

  return {
    myLibraryTop,
    myKeepsTopRevealed,
    canStopRevealing,
    lookTop,
    searchLibrary,
    mill,
    exileTop,
    exileTopFaceDown,
    playTopFaceDown,
    bottomToGraveyard,
    drawFromBottom,
    revealTop,
    stopRevealing,
    keepTopRevealed,
    askFromTop,
    openRevealedTop,
  }
}
