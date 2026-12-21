import { beforeEach, describe, expect, it } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { nextTick } from 'vue'
import { useBinderPreferencesStore } from '../binderPreferences'

describe('binder preferences store', () => {
  beforeEach(() => {
    localStorage.clear()
    setActivePinia(createPinia())
  })

  it('defaults a move to swapping', () => {
    expect(useBinderPreferencesStore().moveMode).toBe('swap')
  })

  it('reads a persisted insert choice and ignores a garbage one', () => {
    localStorage.setItem('tcglense_binder_move_mode', 'insert')
    expect(useBinderPreferencesStore().moveMode).toBe('insert')
    setActivePinia(createPinia())
    localStorage.setItem('tcglense_binder_move_mode', 'sideways')
    expect(useBinderPreferencesStore().moveMode).toBe('swap')
  })

  it('persists a new choice', async () => {
    const prefs = useBinderPreferencesStore()
    prefs.setMoveMode('insert')
    await nextTick()
    expect(localStorage.getItem('tcglense_binder_move_mode')).toBe('insert')
  })
})
