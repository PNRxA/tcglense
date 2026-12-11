import { onScopeDispose, shallowRef, watch, type Ref } from 'vue'

/**
 * `source`, held back until it has stopped changing for `delayMs`: a ref that starts at the
 * source's current value and takes its latest value once a burst of changes has gone quiet.
 * For a reactive value on its way into a query key, so a burst of edits (keystrokes, spinner
 * clicks) costs one request rather than one each. The pending timer is cleared with the
 * calling scope.
 *
 * Held shallowly: the value is replaced, never deep-watched, so an object source should be a
 * `computed` that builds a fresh object when it changes. While a change is pending the
 * returned ref still holds the previous value (`!==` the source's) — a caller that pairs
 * results with the live source can compare the two to tell it is mid-debounce.
 */
export function useDebounced<T>(source: () => T, delayMs: number): Readonly<Ref<T>> {
  const debounced = shallowRef(source()) as Ref<T>
  let timer: ReturnType<typeof setTimeout> | undefined
  watch(source, () => {
    clearTimeout(timer)
    timer = setTimeout(() => {
      timer = undefined
      debounced.value = source()
    }, delayMs)
  })
  onScopeDispose(() => clearTimeout(timer))
  return debounced
}
