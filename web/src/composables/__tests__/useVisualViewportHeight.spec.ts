import { afterEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, nextTick, type Ref } from 'vue'
import { mount } from '@vue/test-utils'
import { useVisualViewportHeight } from '@/composables/useVisualViewportHeight'

/** A stand-in `window.visualViewport`: a height plus a real event target. */
function fakeViewport(height: number) {
  const target = new EventTarget()
  type Listener = (type: string, listener: EventListener) => void
  const viewport = {
    height,
    scale: 1,
    addEventListener: vi.fn<Listener>(target.addEventListener.bind(target)),
    removeEventListener: vi.fn<Listener>(target.removeEventListener.bind(target)),
    resize(next: number) {
      viewport.height = next
      target.dispatchEvent(new Event('resize'))
    },
  }
  return viewport
}

function mountProbe() {
  let height!: Ref<number | null>
  const wrapper = mount(
    defineComponent({
      setup() {
        height = useVisualViewportHeight()
        return () => h('div')
      },
    }),
  )
  return { wrapper, height: () => height.value }
}

const original = Object.getOwnPropertyDescriptor(window, 'visualViewport')

function setViewport(value: unknown) {
  Object.defineProperty(window, 'visualViewport', { value, configurable: true })
}

afterEach(() => {
  if (original) Object.defineProperty(window, 'visualViewport', original)
  else delete (window as { visualViewport?: unknown }).visualViewport
})

describe('useVisualViewportHeight', () => {
  it('reads the height on mount and follows resizes', async () => {
    const viewport = fakeViewport(800)
    setViewport(viewport)
    const { wrapper, height } = mountProbe()
    expect(height()).toBe(800)

    // The on-screen keyboard comes up: only the visual viewport shrinks.
    viewport.resize(430)
    await nextTick()
    expect(height()).toBe(430)
    wrapper.unmount()
  })

  it('ignores a pinch zoom (height × scale)', async () => {
    const viewport = fakeViewport(800)
    setViewport(viewport)
    const { wrapper, height } = mountProbe()
    viewport.scale = 2
    viewport.resize(400)
    await nextTick()
    expect(height()).toBe(800)
    wrapper.unmount()
  })

  it('removes its listener on unmount', () => {
    const viewport = fakeViewport(800)
    setViewport(viewport)
    const { wrapper, height } = mountProbe()
    const listener = viewport.addEventListener.mock.calls[0]![1]
    wrapper.unmount()
    expect(viewport.removeEventListener).toHaveBeenCalledWith('resize', listener)
    viewport.resize(300)
    expect(height()).toBe(800)
  })

  it('is null (no cap) where there is no visual viewport', () => {
    setViewport(undefined)
    const { wrapper, height } = mountProbe()
    expect(height()).toBeNull()
    expect(() => wrapper.unmount()).not.toThrow()
  })
})
