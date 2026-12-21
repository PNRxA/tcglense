import { defineStore } from 'pinia'
import { persistedBoolRef, persistedRef } from '@/lib/persistedRef'
import {
  formatScanDestination,
  parseScanDestination,
  type ScanDestinationKey,
} from '@/lib/scanDestination'

// Personal behaviour preferences for the card scanner (like the card size / theme), so they
// live in localStorage rather than server state and follow the browser they were set in.
const AUTO_SCROLL_TO_REVIEW_KEY = 'tcglense_scan_auto_scroll_review'
const DESTINATION_KEY = 'tcglense_scan_destination'

const isString = (value: unknown): value is string => typeof value === 'string'

export const useScanPreferencesStore = defineStore('scanPreferences', () => {
  // On the single-column (mobile/tablet) layout the review panel sits below the camera, so a
  // fresh match lands off-screen. When on (the default), a successful scan scrolls the review
  // into view automatically and finishing with it (Add card / Discard) scrolls back to the
  // camera; turn it off to keep the camera framed and move between them on demand.
  const autoScrollToReview = persistedBoolRef(AUTO_SCROLL_TO_REVIEW_KEY, true)

  function setAutoScrollToReview(next: boolean) {
    autoScrollToReview.value = next
  }

  // Where the last scanning session wrote (`lib/scanDestination.ts`'s key), restored on the
  // next visit when that binder/deck still exists. Only the place is remembered — never the
  // "also add to my collection" switch, which is a per-session yes.
  const lastDestination = persistedRef(DESTINATION_KEY, 'collection', isString)

  function destination(): ScanDestinationKey {
    return parseScanDestination(lastDestination.value)
  }

  function setDestination(next: ScanDestinationKey) {
    lastDestination.value = formatScanDestination(next)
  }

  return { autoScrollToReview, setAutoScrollToReview, lastDestination, destination, setDestination }
})
