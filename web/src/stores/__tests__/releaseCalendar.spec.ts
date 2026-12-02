import { beforeEach, describe, expect, it } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { nextTick } from 'vue'
import { useReleaseCalendarStore } from '../releaseCalendar'

describe('release calendar store', () => {
  beforeEach(() => {
    localStorage.clear()
    setActivePinia(createPinia())
  })

  describe('hide empty months', () => {
    it('defaults to on when nothing is stored', () => {
      expect(useReleaseCalendarStore().hideEmpty).toBe(true)
    })

    it('reads a persisted true ("1") and false ("0")', () => {
      localStorage.setItem('tcglense_releases_hide_empty', '0')
      expect(useReleaseCalendarStore().hideEmpty).toBe(false)
      setActivePinia(createPinia())
      localStorage.setItem('tcglense_releases_hide_empty', '1')
      expect(useReleaseCalendarStore().hideEmpty).toBe(true)
    })

    it('ignores an invalid stored value', () => {
      localStorage.setItem('tcglense_releases_hide_empty', 'yes please')
      expect(useReleaseCalendarStore().hideEmpty).toBe(true)
    })

    it('persists the flag as "1"/"0"', async () => {
      const store = useReleaseCalendarStore()
      store.setHideEmpty(false)
      await nextTick()
      expect(store.hideEmpty).toBe(false)
      expect(localStorage.getItem('tcglense_releases_hide_empty')).toBe('0')
      store.setHideEmpty(true)
      await nextTick()
      expect(store.hideEmpty).toBe(true)
      expect(localStorage.getItem('tcglense_releases_hide_empty')).toBe('1')
    })
  })
})
