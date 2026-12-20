import { onBeforeUnmount, onMounted, ref, type Ref } from 'vue'

/**
 * The visual viewport's height, kept live — `null` where the browser has no
 * `window.visualViewport` (and before mount). Measured in unzoomed CSS px (`height × scale`),
 * so a pinch zoom leaves it alone and only something covering the screen shrinks it.
 *
 * The visual viewport is what is actually on screen. Zoom aside, it only differs from the
 * layout viewport (what `vh`/`dvh` and `position: fixed` measure) when something covers part
 * of the page without resizing it — chiefly Chrome Android's on-screen keyboard. A panel
 * capped to this height stays above the keyboard instead of running underneath it. On a
 * desktop the two are equal, so a cap of `min(100dvh, this)` changes nothing there.
 */
export function useVisualViewportHeight(): Ref<number | null> {
  const height = ref<number | null>(null)
  let viewport: VisualViewport | null = null

  function update() {
    height.value = viewport ? viewport.height * (viewport.scale || 1) : null
  }

  onMounted(() => {
    viewport = typeof window !== 'undefined' ? (window.visualViewport ?? null) : null
    if (!viewport) return
    update()
    viewport.addEventListener('resize', update)
  })

  onBeforeUnmount(() => {
    viewport?.removeEventListener('resize', update)
    viewport = null
  })

  return height
}
