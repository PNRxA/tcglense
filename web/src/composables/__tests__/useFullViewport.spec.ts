import { beforeEach, describe, expect, it } from 'vitest'
import { effectScope, nextTick, ref } from 'vue'
import { createPinia, setActivePinia } from 'pinia'
import { useFullViewport } from '@/composables/useFullViewport'
import { useShellStore } from '@/stores/shell'

describe('useFullViewport', () => {
  beforeEach(() => setActivePinia(createPinia()))

  it('holds the viewport while active and gives it back', async () => {
    const shell = useShellStore()
    const active = ref(false)
    const scope = effectScope()
    scope.run(() => useFullViewport(active))
    expect(shell.fullViewport).toBe(false)

    active.value = true
    await nextTick()
    expect(shell.fullViewport).toBe(true)

    active.value = false
    await nextTick()
    expect(shell.fullViewport).toBe(false)
    scope.stop()
    expect(shell.fullViewport).toBe(false)
  })

  it('releases on leaving the page, without dropping another page’s claim', () => {
    const shell = useShellStore()
    const leaving = effectScope()
    const arriving = effectScope()
    leaving.run(() => useFullViewport(ref(true)))
    arriving.run(() => useFullViewport(ref(true)))

    leaving.stop()
    expect(shell.fullViewport).toBe(true)
    arriving.stop()
    expect(shell.fullViewport).toBe(false)
  })
})
