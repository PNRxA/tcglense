import { computed, ref, watch, type Ref } from 'vue'
import { ApiError } from '@/lib/api'
import { useDraftSessionQuery, usePickDraftCard } from '@/composables/useDraft'

// The draft session page's engine: the session read, the selected card, the pick and what to
// announce after it. The view and its components only render what this hands them.
//
// Picking is two steps — select, then "Pick" — so a stray tap on a phone never spends a pick,
// while a double-click (or Enter on a focused card) picks at once for the mouse and keyboard.
// The selection is keyed on the pick number, so a new pack never inherits the last one's
// highlighted slot.
export function useDraftTable(game: Ref<string>, id: Ref<number>) {
  const session = useDraftSessionQuery(game, id)
  const view = computed(() => session.data.value ?? null)
  const pick = usePickDraftCard()

  const selected = ref<number | null>(null)
  /**
   * "Pick 4: you picked X." — read out by the page's polite live region after each pick. The
   * pick number keeps two picks of the same card from being the same text (a live region
   * announces only a change).
   */
  const announcement = ref('')
  const error = ref<string | null>(null)

  watch(
    () => view.value?.pick_number,
    () => {
      selected.value = null
    },
  )

  const pack = computed(() => view.value?.pack ?? [])
  const complete = computed(() => view.value?.status === 'complete')
  const busy = computed(() => pick.isPending.value)

  function select(index: number) {
    if (busy.value || index < 0 || index >= pack.value.length) return
    selected.value = index
    error.value = null
  }

  async function confirm(index: number | null = selected.value) {
    const current = view.value
    if (index === null || !current || busy.value || complete.value) return
    const card = current.pack[index]
    if (!card) return
    error.value = null
    try {
      await pick.mutateAsync({
        game: game.value,
        id: id.value,
        pickNumber: current.pick_number,
        index,
      })
      announcement.value = `Pick ${current.pick_number}: you picked ${card.card.name}.`
    } catch (failure) {
      if (failure instanceof ApiError && failure.status === 409) {
        // The table moved on without this tab (or the draft finished); it has been refetched.
        error.value = 'This pack had already moved on — here is the table as it stands now.'
      } else {
        error.value =
          failure instanceof ApiError ? failure.message : "That pick didn't go through. Retry."
      }
    }
  }

  return { session, view, pack, complete, busy, selected, announcement, error, select, confirm }
}
