import { onScopeDispose, readonly, ref, type Ref } from 'vue'

/** How often the shared clock ticks. A second, because a countdown shows seconds when close. */
export const NOW_TICK_MS = 1000

// One clock for the whole app, ref-counted: the first subscriber starts the interval, the last
// one to leave stops it. A page with several countdowns therefore runs one timer, and a page
// with none runs no timer at all.
const now = ref(Date.now())
let subscribers = 0
let timer: ReturnType<typeof setInterval> | undefined

function tick() {
  now.value = Date.now()
}

/**
 * A reactive "now" (epoch ms) that ticks every [`NOW_TICK_MS`] while anything is subscribed.
 * The subscription lives as long as the calling scope (a component's setup), and is released
 * with it — mount the subscriber only while something is actually counting down.
 */
export function useNow(): Readonly<Ref<number>> {
  subscribers += 1
  tick()
  timer ??= setInterval(tick, NOW_TICK_MS)

  let released = false
  onScopeDispose(() => {
    if (released) return
    released = true
    subscribers -= 1
    if (subscribers === 0 && timer !== undefined) {
      clearInterval(timer)
      timer = undefined
    }
  })
  return readonly(now)
}
