import { computed, ref, watch, type ComputedRef, type Ref } from 'vue'
import type { PlayTableApi } from '@/composables/usePlayTable'
import { PLAY_LIBRARY_COUNT_MAX, PLAY_PEEK_STALE_CODES } from '@/lib/playTable'
import type { PlayCardView, PlayPeek, PlayPlacement, PlayZone } from '@/lib/api/play'

/**
 * The client half of a peek: the zone viewer's lists while it shows a `look_top` /
 * `search_library` answer, and the rules that keep those lists honest.
 *
 * A peek is a photograph of the library taken when the server answered, and the server can
 * invalidate it at any moment — a shuffle, a draw, a mulligan or a card put into the library
 * clears the seat's peek (`SeatState::peeked`), after which every `move_library_card` naming
 * a card from it answers `no_such_card` — as does every id a shuffle, mulligan or random
 * bottoming re-minted (the old ids arrive in `patch.removed` and are simply unknown after it).
 * Four rules follow:
 *
 * 1. **A pull is optimistic, and a refusal undoes it.** Pulling a card drops it from the lists
 *    at once (so "put back in this order" never names a card that left), but the action id
 *    `send` returned is remembered; when an `error` echoes that id, the card goes back where
 *    it was among the cards around it — it never left the library, and the list must not say
 *    it did.
 * 2. **A refusal that means "stale" (`PLAY_PEEK_STALE_CODES`) marks the whole peek stale.**
 *    Nothing else in it can be trusted to be addressable, so the viewer stops offering moves
 *    and says so, with a button to look again. Looking again is a new `look_top` /
 *    `search_library`, which the log records — so it is the player's press, never a silent
 *    refetch behind their back.
 * 3. **What the client can see coming, it doesn't wait to be refused for.** My library count
 *    rising above what it was when the peek landed means a card entered it (which clears the
 *    peek); falling below what my own in-flight pulls account for means something else took
 *    cards off it (a draw, which clears it). Either is stale. A shuffle or mulligan from
 *    another tab that leaves the count where it was is invisible here — rule 2 catches it on
 *    the next press.
 * 4. **A dropped connection makes the in-flight pulls unknowable.** A refusal comes back only on
 *    the socket that carried the action, so when the socket drops with pulls sent from this
 *    peek, they may have landed or been lost; the peek is marked stale (the dialog stays open
 *    across the reconnect, offering "look again") rather than left trusting a list that may
 *    be off by a card.
 *
 * The dialog's own Shuffle closes the viewer instead: Magic's "search, then shuffle" ends the
 * search, and a peek the shuffle just cleared is not something to leave on screen.
 */
export interface PlayPeekSession {
  peek: ComputedRef<PlayPeek | null>
  /** The look-at-top cards in the order the player arranged them, minus what was pulled. */
  ordered: Ref<PlayCardView[]>
  /** Ids pulled out of this peek (a search's list hides them). */
  pulled: Ref<Set<number>>
  /** The server no longer recognises this peek: offer nothing but looking again. */
  stale: Ref<boolean>
  /** Whether a move out of this peek may be offered right now. */
  canMove: ComputedRef<boolean>
  /**
   * Move one of my library cards out of the look (or off my own revealed top, which the same
   * dialog lists): `faceDown` puts it onto the battlefield face down.
   */
  pull: (
    card: PlayCardView,
    zone: PlayZone,
    placement?: PlayPlacement | null,
    faceDown?: boolean,
  ) => void
  moveUp: (index: number, delta: number) => void
  /** Ask the server for a fresh peek of the same kind (and size). */
  lookAgain: () => void
}

interface PendingPull {
  card: PlayCardView
  /**
   * The ids that followed it in `ordered` when it was pulled, nearest first. A refusal puts it
   * back before the first of them still listed — a position *relative* to its neighbours, so
   * two pulls refused in either order restore the arrangement the player had (an absolute
   * index drifts as soon as a second pull has also left the list). `null`: it wasn't in
   * `ordered` (a search's list), so there is no place to restore.
   */
  after: number[] | null
  /** Whether the move takes it out of the library (a bottoming stays in it). */
  leaves: boolean
}

/** Put `card` back before the first of `after` still in `list` (at the end when none is). */
function restoreBefore(list: PlayCardView[], card: PlayCardView, after: number[]): PlayCardView[] {
  const next = [...list]
  for (const id of after) {
    const at = next.findIndex((entry) => entry.id === id)
    if (at >= 0) {
      next.splice(at, 0, card)
      return next
    }
  }
  next.push(card)
  return next
}

export function usePlayPeek(table: PlayTableApi): PlayPeekSession {
  const store = table.store
  const peek = computed(() => store.peek)
  const ordered = ref<PlayCardView[]>([])
  const pulled = ref(new Set<number>())
  const stale = ref(false)

  /** Pulls sent from this peek and not yet refused, by the action id the refusal will echo. */
  let pending = new Map<number, PendingPull>()
  /** My library count when the peek landed. */
  let baseline: number | null = null
  /** How many sent pulls take a card out of the library (until one is refused). */
  let leaving = 0
  /** How many cards the peek showed, so "look again" asks for the same number. */
  let shown = 0

  watch(
    peek,
    (next) => {
      ordered.value = next ? [...next.cards] : []
      pulled.value = new Set()
      stale.value = false
      pending = new Map()
      leaving = 0
      shown = next?.cards.length ?? 0
      baseline = next ? (store.mySeat?.library_count ?? null) : null
    },
    { immediate: true },
  )

  const canMove = computed(() => !stale.value && table.canAct.value)

  function pull(
    card: PlayCardView,
    zone: PlayZone,
    placement: PlayPlacement | null = null,
    faceDown = false,
  ) {
    if (!canMove.value) return
    // No position onto the battlefield: the server files it into the row for its type — a
    // face-down card into the creature row, so its row can't give it away.
    const id = table.moveLibraryCard(card.id, zone, { placement, faceDown: faceDown ? true : null })
    // Not sent (offline, or the gate said no): nothing moved, so nothing changes on screen.
    if (id === null) return
    const leaves = zone !== 'library'
    const index = ordered.value.findIndex((entry) => entry.id === card.id)
    const after = index < 0 ? null : ordered.value.slice(index + 1).map((entry) => entry.id)
    pending.set(id, { card, after, leaves })
    if (leaves) leaving += 1
    // It has left the library (or the top of it): drop it from both lists, so what is on
    // screen is what a `reorder_top` may still name.
    ordered.value = ordered.value.filter((entry) => entry.id !== card.id)
    pulled.value = new Set(pulled.value).add(card.id)
  }

  // Rule 1 and 2: a refusal of one of my pulls.
  watch(
    () => store.lastError,
    (error) => {
      if (!error || error.id === null) return
      const sent = pending.get(error.id)
      if (!sent) return
      pending.delete(error.id)
      if (sent.leaves) leaving -= 1
      if (sent.after !== null) ordered.value = restoreBefore(ordered.value, sent.card, sent.after)
      const back = new Set(pulled.value)
      back.delete(sent.card.id)
      pulled.value = back
      // Stale is a property of a peek: a refused pull off my revealed top (no peek open) has
      // nothing to go stale — the store's list is already the server's.
      if (PLAY_PEEK_STALE_CODES.has(error.code) && peek.value) stale.value = true
    },
  )

  // Rule 4: the connection my pulls rode dropped. A refusal is only ever echoed on the socket
  // that carried the action, so a pull still pending then can no longer be accounted for —
  // it may have landed, or been lost with the frame. Nothing can say which (a success has no
  // ack of its own), so the peek is stale: the player looks again rather than trust a list
  // that may be off by a card, and the bookkeeping for those pulls is dropped with it.
  watch(
    () => store.connection,
    (state, previous) => {
      if (previous !== 'open' || state === 'open' || pending.size === 0) return
      pending = new Map()
      leaving = 0
      if (peek.value) stale.value = true
    },
  )

  // Rule 3: a library count my own pulls can't explain.
  watch(
    () => store.mySeat?.library_count,
    (count) => {
      if (!peek.value || baseline === null || count === undefined) return
      if (count > baseline || count < baseline - leaving) stale.value = true
    },
  )

  function moveUp(index: number, delta: number) {
    const next = [...ordered.value]
    const target = index + delta
    const card = next[index]
    const swap = next[target]
    if (!card || !swap) return
    next[index] = swap
    next[target] = card
    ordered.value = next
  }

  function lookAgain() {
    const current = peek.value
    if (!current || !table.canAct.value) return
    if (current.kind === 'look_top') {
      const n = Math.min(PLAY_LIBRARY_COUNT_MAX, Math.max(1, shown))
      table.send({ type: 'look_top', n })
    } else {
      table.searchLibrary()
    }
  }

  return { peek, ordered, pulled, stale, canMove, pull, moveUp, lookAgain }
}
