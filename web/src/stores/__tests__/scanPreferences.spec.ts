import { beforeEach, describe, expect, it } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { nextTick } from 'vue'
import { useScanPreferencesStore } from '../scanPreferences'

describe('scan preferences store', () => {
  beforeEach(() => {
    localStorage.clear()
    setActivePinia(createPinia())
  })

  it('defaults auto-scroll to review on', () => {
    const prefs = useScanPreferencesStore()
    expect(prefs.autoScrollToReview).toBe(true)
  })

  it('reads a persisted off choice', () => {
    localStorage.setItem('tcglense_scan_auto_scroll_review', '0')
    const prefs = useScanPreferencesStore()
    expect(prefs.autoScrollToReview).toBe(false)
  })

  it('reads a persisted on choice', () => {
    localStorage.setItem('tcglense_scan_auto_scroll_review', '1')
    const prefs = useScanPreferencesStore()
    expect(prefs.autoScrollToReview).toBe(true)
  })

  it('persists a new choice to localStorage', async () => {
    const prefs = useScanPreferencesStore()
    prefs.setAutoScrollToReview(false)
    await nextTick()
    expect(prefs.autoScrollToReview).toBe(false)
    expect(localStorage.getItem('tcglense_scan_auto_scroll_review')).toBe('0')

    prefs.setAutoScrollToReview(true)
    await nextTick()
    expect(localStorage.getItem('tcglense_scan_auto_scroll_review')).toBe('1')
  })

  it('defaults hands-free off and persists the choice', async () => {
    const prefs = useScanPreferencesStore()
    expect(prefs.handsFree).toBe(false)
    prefs.setHandsFree(true)
    await nextTick()
    setActivePinia(createPinia())
    expect(useScanPreferencesStore().handsFree).toBe(true)
  })

  it('defaults the destination to the collection', () => {
    expect(useScanPreferencesStore().destination()).toEqual({ kind: 'collection' })
  })

  it('remembers the last destination as its key', async () => {
    const prefs = useScanPreferencesStore()
    prefs.setDestination({ kind: 'binder', binderId: 4, gapsOnly: true })
    await nextTick()
    expect(localStorage.getItem('tcglense_scan_destination')).toBe('binder:4:gaps')
    setActivePinia(createPinia())
    expect(useScanPreferencesStore().destination()).toEqual({
      kind: 'binder',
      binderId: 4,
      gapsOnly: true,
    })
  })

  it('reads a garbled stored destination as the collection', () => {
    localStorage.setItem('tcglense_scan_destination', 'binder:nope')
    expect(useScanPreferencesStore().destination()).toEqual({ kind: 'collection' })
  })
})
