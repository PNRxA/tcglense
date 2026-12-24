import { defineStore } from 'pinia'
import { persistedBoolRef } from '@/lib/persistedRef'

// Whether the browse pages show their filter column (xl and up; narrower windows use the
// Filters popover). A personal display preference like the card size, so it lives in
// localStorage and applies to every browse page, not in the URL.
const STORAGE_KEY = 'tcglense_filter_column'

export const useFilterColumnStore = defineStore('filterColumn', () => {
  const shown = persistedBoolRef(STORAGE_KEY, true)

  function toggle() {
    shown.value = !shown.value
  }

  return { shown, toggle }
})
