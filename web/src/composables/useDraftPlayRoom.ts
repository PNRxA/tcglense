import { computed, ref } from 'vue'
import { useRouter } from 'vue-router'
import { ApiError, type LoadPlayDeckBody } from '@/lib/api'
import { useCreatePlayRoom, useLoadPlaySeatDeck } from '@/composables/usePlayRooms'
import { draftRoomLabel } from '@/lib/draft'
import { rememberSeatToken } from '@/lib/playSeat'
import { playRoomPath } from '@/lib/tools'

// "Play against the bots": open a two-seat constructed room, sit the user's drafted deck down
// at the host's seat, and walk into the lobby — where the user's AI assistant takes the other
// chair with a bot's deck (`load_play_deck`'s `draft_id` + `draft_seat`).
//
// It is the play hub's own create path (`useCreatePlayRoom` + `rememberSeatToken` before the
// navigation, so a refresh on the way in can't cost the host their seat) followed by the
// lobby's own deck load. The room URL carries `?draft=&bot=` so the lobby's assistant hint can
// name the deck to ask for.
//
// **Which deck.** The saved deck when there is one and it has cards to play with; otherwise
// (never saved, the saved deck deleted, or saved without the auto-build — only a Pool
// maybeboard, "no cards to play with") the draft's own seat 0, i.e. the auto-built 40
// (`{ source: 'draft', seat: 0 }`). So the button works for any finished draft.
//
// **One room per panel.** The room is created once and reused: a retry after a failed load
// only retries the load (and the fallback), so repeated clicks never pile up open lobbies
// against the host's open-table cap. A room that has since gone (closed, evicted) is forgotten
// and the next click opens a fresh one.
interface OpenedRoom {
  game: string
  code: string
  seatId: number
  seatToken: string
}

/** The room or this panel's seat in it no longer exists (closed, evicted, the seat removed). */
function roomGone(failure: ApiError): boolean {
  return failure.status === 401 || /\b(room|seat) not found\b/i.test(failure.message)
}

export function useDraftPlayRoom() {
  const router = useRouter()
  const create = useCreatePlayRoom()
  const load = useLoadPlaySeatDeck()
  const error = ref<string | null>(null)
  /** The room opened when the deck then failed to load — the panel links to it. */
  const openedRoom = ref<{ path: string; query: Record<string, string> } | null>(null)
  /** The room this panel opened, reused by a retry. */
  let room: OpenedRoom | null = null
  /** Held from the click until the navigation settles, so a double click can't open two rooms. */
  const opening = ref(false)
  const busy = computed(() => opening.value || create.isPending.value || load.isPending.value)

  async function loadInto(target: OpenedRoom, body: LoadPlayDeckBody) {
    await load.mutateAsync({
      game: target.game,
      code: target.code,
      seatId: target.seatId,
      seatToken: target.seatToken,
      body,
    })
  }

  async function open(opts: {
    game: string
    draftId: number
    deckId: number | null
    productName: string
    botSeat: number
  }) {
    if (opening.value) return
    opening.value = true
    error.value = null
    openedRoom.value = null
    try {
      if (!room || room.game !== opts.game) {
        const created = await create.mutateAsync({
          game: opts.game,
          body: { label: draftRoomLabel(opts.productName), format: 'constructed', max_players: 2 },
        })
        rememberSeatToken(opts.game, created.room.code, created.seat_token)
        room = {
          game: opts.game,
          code: created.room.code,
          seatId: created.seat.id,
          seatToken: created.seat_token,
        }
      }
      const current = room
      const target = {
        path: playRoomPath(opts.game, current.code),
        query: { draft: String(opts.draftId), bot: String(opts.botSeat) },
      }
      const drafted: LoadPlayDeckBody = { source: 'draft', session_id: opts.draftId, seat: 0 }
      try {
        if (opts.deckId === null) {
          await loadInto(current, drafted)
        } else {
          try {
            await loadInto(current, { source: 'deck', deck_id: opts.deckId })
          } catch (failure) {
            // A saved deck with nothing to play (only its Pool) or since deleted: the draft's
            // own auto-build instead. Anything else (the room gone, a network error) is real.
            const fallsBack =
              failure instanceof ApiError &&
              (failure.status === 422 ||
                (failure.status === 404 && /\bdeck not found\b/i.test(failure.message)))
            if (!fallsBack) throw failure
            await loadInto(current, drafted)
          }
        }
      } catch (failure) {
        if (failure instanceof ApiError && roomGone(failure)) {
          // The room (or the seat) is gone: forget it, so the next click opens a fresh one.
          room = null
          error.value =
            `The room has closed, so the deck didn't load (${failure.message}). ` +
            'Retry to open a new one.'
          return
        }
        // The room exists and is yours, and the lobby's own deck picker can load another deck
        // — but say why this one didn't sit down before sending anyone there. A retry reuses
        // this room.
        error.value =
          failure instanceof ApiError
            ? `The room is open, but the deck didn't load: ${failure.message}`
            : "The room is open, but the deck didn't load."
        openedRoom.value = target
        return
      }
      await router.push(target).catch(() => undefined)
    } catch (failure) {
      error.value =
        failure instanceof ApiError ? failure.message : "Couldn't open a room. Please retry."
    } finally {
      opening.value = false
    }
  }

  return { open, busy, error, openedRoom }
}
