import { defineStore } from 'pinia'
import { isBinderMoveMode, type BinderMoveMode } from '@/lib/binderArrange'
import { persistedRef } from '@/lib/persistedRef'

// How a binder card picked up with "Move…" (or dragged) lands — swapping with the card in the
// target pocket, or inserting there with the cards between shifting along. A personal working
// preference like the deck view mode, so it lives in localStorage and follows the browser it was
// set in; the last mode used is the next move's default.
const MOVE_MODE_KEY = 'tcglense_binder_move_mode'

export const useBinderPreferencesStore = defineStore('binderPreferences', () => {
  const moveMode = persistedRef<BinderMoveMode>(MOVE_MODE_KEY, 'swap', isBinderMoveMode)

  function setMoveMode(next: BinderMoveMode) {
    moveMode.value = next
  }

  return { moveMode, setMoveMode }
})
