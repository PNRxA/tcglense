import { computed, ref } from 'vue'
import { useRouter } from 'vue-router'
import { ApiError } from '@/lib/api'
import { useCreatePlayRoom, useLoadPlaySeatDeck } from '@/composables/usePlayRooms'
import { draftRoomLabel } from '@/lib/draft'
import { rememberSeatToken } from '@/lib/playSeat'
import { playRoomPath } from '@/lib/tools'

// "Play against the bots": open a two-seat constructed room, sit the saved draft deck down at
// the host's seat, and walk into the lobby — where the user's AI assistant takes the other
// chair with a bot's deck (`load_play_deck`'s `draft_id` + `draft_seat`).
//
// It is the play hub's own create path (`useCreatePlayRoom` + `rememberSeatToken` before the
// navigation, so a refresh on the way in can't cost the host their seat) followed by the
// lobby's own deck load. The room URL carries `?draft=&bot=` so the lobby's assistant hint can
// name the deck to ask for.
export function useDraftPlayRoom() {
  const router = useRouter()
  const create = useCreatePlayRoom()
  const load = useLoadPlaySeatDeck()
  const error = ref<string | null>(null)
  /** The room opened when the deck then failed to load — the panel links to it. */
  const openedRoom = ref<{ path: string; query: Record<string, string> } | null>(null)
  /** Held from the click until the navigation settles, so a double click can't open two rooms. */
  const opening = ref(false)
  const busy = computed(() => opening.value || create.isPending.value || load.isPending.value)

  async function open(opts: {
    game: string
    draftId: number
    deckId: number
    productName: string
    botSeat: number
  }) {
    if (opening.value) return
    opening.value = true
    error.value = null
    openedRoom.value = null
    try {
      const created = await create.mutateAsync({
        game: opts.game,
        body: { label: draftRoomLabel(opts.productName), format: 'constructed', max_players: 2 },
      })
      const code = created.room.code
      rememberSeatToken(opts.game, code, created.seat_token)
      const target = {
        path: playRoomPath(opts.game, code),
        query: { draft: String(opts.draftId), bot: String(opts.botSeat) },
      }
      try {
        await load.mutateAsync({
          game: opts.game,
          code,
          seatId: created.seat.id,
          seatToken: created.seat_token,
          body: { source: 'deck', deck_id: opts.deckId },
        })
      } catch (failure) {
        // The room exists and is yours, and the lobby's own deck picker can load another deck
        // — but say why this one didn't sit down (a deck saved without the auto-build has
        // only a pool, "no cards to play with") before sending anyone there.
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
