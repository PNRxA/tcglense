import { onScopeDispose, watch, type Ref } from 'vue'
import { useShellStore } from '@/stores/shell'

/** Hide the site's chrome while `active` is true, and always give it back with the owning scope. */
export function useFullViewport(active: Readonly<Ref<boolean>>): void {
  const shell = useShellStore()
  let held = false

  function hold(next: boolean) {
    if (next === held) return
    held = next
    if (next) shell.claim()
    else shell.release()
  }

  watch(active, hold, { immediate: true })
  onScopeDispose(() => hold(false))
}
