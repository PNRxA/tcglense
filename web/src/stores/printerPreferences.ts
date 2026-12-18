import { defineStore } from 'pinia'
import { persistedNumberRef } from '@/lib/persistedRef'

// The printer the print dialog last sent to — a per-browser convenience (like the card size),
// so it lives in localStorage. 0 = none remembered. A remembered printer that has since been
// unpaired is simply not found in the list, and the dialog falls back to the first one.
const STORAGE_KEY = 'tcglense_last_printer_id'

function sanitizeId(value: number): number {
  return Number.isInteger(value) && value > 0 ? value : 0
}

export const usePrinterPreferencesStore = defineStore('printerPreferences', () => {
  const lastPrinterId = persistedNumberRef(STORAGE_KEY, 0, sanitizeId)

  function remember(id: number) {
    lastPrinterId.value = sanitizeId(id)
  }

  return { lastPrinterId, remember }
})
