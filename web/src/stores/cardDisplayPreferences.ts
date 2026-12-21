import { defineStore } from 'pinia'
import { persistedNumberRef } from '@/lib/persistedRef'

// The display "Send to display" last sent to — a per-browser convenience (like the card size),
// so it lives in localStorage. 0 = none remembered. A remembered display that has since been
// unpaired is simply not found in the list, and the dialog falls back to the first one.
const STORAGE_KEY = 'tcglense_last_card_display_id'

function sanitizeId(value: number): number {
  return Number.isInteger(value) && value > 0 ? value : 0
}

export const useCardDisplayPreferencesStore = defineStore('cardDisplayPreferences', () => {
  const lastDisplayId = persistedNumberRef(STORAGE_KEY, 0, sanitizeId)

  function remember(id: number) {
    lastDisplayId.value = sanitizeId(id)
  }

  return { lastDisplayId, remember }
})
