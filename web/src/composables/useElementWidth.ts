import { onBeforeUnmount, onMounted, ref, type Ref } from 'vue'

/** The live content width of an element, measured off its own box with a `ResizeObserver`
 * (a window `resize` listener where there is none). `fallback` until it has been measured —
 * and in a test environment, which lays nothing out. */
export function useElementWidth(el: Ref<HTMLElement | null>, fallback = 640): Ref<number> {
  const width = ref(fallback)
  const measure = () => {
    const measured = el.value?.clientWidth ?? 0
    width.value = measured > 0 ? measured : fallback
  }
  let observer: ResizeObserver | null = null
  onMounted(() => {
    measure()
    if (typeof ResizeObserver !== 'undefined' && el.value) {
      observer = new ResizeObserver(measure)
      observer.observe(el.value)
    } else {
      window.addEventListener('resize', measure)
    }
  })
  onBeforeUnmount(() => {
    observer?.disconnect()
    observer = null
    window.removeEventListener('resize', measure)
  })
  return width
}
