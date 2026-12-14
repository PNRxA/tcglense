import { computed, onScopeDispose, watch } from 'vue'
import type { usePlayRoomStore } from '@/stores/playRoom'

/** How long one announced outcome stays on the table. */
export const PLAY_ANNOUNCEMENT_MS = 6000

/**
 * The timing half of the table's announcement banner.
 *
 * The store decides *what* is news (`announcements`: `random` log lines that arrived by patch,
 * never a snapshot's backlog, capped at three); this gives each one {@link PLAY_ANNOUNCEMENT_MS}
 * on screen and then dismisses it. One timer per entry, started when it first appears, so a
 * burst of rolls leaves in the order it arrived; an entry the cap pushed out early loses its
 * timer with it.
 */
export function usePlayAnnouncements(
  store: ReturnType<typeof usePlayRoomStore>,
  durationMs = PLAY_ANNOUNCEMENT_MS,
) {
  const timers = new Map<number, ReturnType<typeof setTimeout>>()

  watch(
    () => store.announcements,
    (entries) => {
      const live = new Set(entries.map((entry) => entry.id))
      for (const [id, timer] of timers) {
        if (live.has(id)) continue
        clearTimeout(timer)
        timers.delete(id)
      }
      for (const entry of entries) {
        if (timers.has(entry.id)) continue
        timers.set(
          entry.id,
          setTimeout(() => {
            timers.delete(entry.id)
            store.dismissAnnouncement(entry.id)
          }, durationMs),
        )
      }
    },
    { immediate: true },
  )

  onScopeDispose(() => {
    for (const timer of timers.values()) clearTimeout(timer)
    timers.clear()
  })

  return { entries: computed(() => store.announcements) }
}
