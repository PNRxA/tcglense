import { computed } from 'vue'
import { defineStore } from 'pinia'
import { persistedRef } from '@/lib/persistedRef'

// Display preferences for the release calendar. Personal, like the card size / theme, so they
// live in localStorage and apply to every game's calendar — never in the URL, and never in the
// calendar request (that URL is the same for every visitor; see `calendarWindow`).
const HIDE_EMPTY_KEY = 'tcglense_releases_hide_empty'

type Flag = '1' | '0'
function isFlag(value: unknown): value is Flag {
  return value === '1' || value === '0'
}

export const useReleaseCalendarStore = defineStore('releaseCalendar', () => {
  // Hide the months with nothing to show (on by default). Stored as "1"/"0" like the other
  // toggle preferences, but read through a validator so an absent *or* unreadable value falls
  // back to the default — `persistedBoolRef` would read garbage as off.
  const hideEmptyFlag = persistedRef<Flag>(HIDE_EMPTY_KEY, '1', isFlag)
  const hideEmpty = computed(() => hideEmptyFlag.value === '1')

  function setHideEmpty(next: boolean) {
    hideEmptyFlag.value = next ? '1' : '0'
  }

  return { hideEmpty, setHideEmpty }
})
