import { computed, type Ref } from 'vue'
import { useOwnedCounts } from '@/composables/useCollection'
import type { BinderDetail } from '@/lib/api'
import { binderCards, binderOwnership, type BinderOwnership } from '@/lib/binderOwnership'

// The signed-in viewer's "you own" overlay on someone else's public binder: which of its
// printings are in the viewer's **own** collection. The public binder payload never carries a
// per-viewer field (it is the same for every visitor); this is a separate authed read through
// the collection's batched counts seam (`useOwnedCounts` → `POST /api/collection/{game}/owned`,
// chunked under the server's id cap), so it rides the collection's own query key — any
// collection write's invalidation, and the identity-change cache reset, already cover it.
//
// `enabled` is the caller's gate (signed in, and not the viewer's own binder). Until it is on
// *and* the counts reflect this binder's printings (`ready`), the overlay is empty, so nothing
// flashes "you own 0" — or a previous binder's answer — while the counts load.

const EMPTY: BinderOwnership = { bySlot: new Map(), summary: { matched: 0, total: 0, pages: [] } }

export function useBinderOwnership(
  game: Ref<string>,
  binder: Ref<Pick<BinderDetail, 'rows' | 'cols' | 'slots'> | undefined>,
  enabled: Ref<boolean>,
) {
  const cards = computed(() => binderCards(binder.value?.slots ?? []))
  const counts = useOwnedCounts(game, cards, { enabled })

  const ready = computed(() => enabled.value && !!binder.value && counts.ready.value)
  const overlay = computed<BinderOwnership>(() => {
    const b = binder.value
    if (!ready.value || !b) return EMPTY
    return binderOwnership(b.slots, counts.ownership.value, b.rows, b.cols)
  })

  return {
    ready,
    /** Per slot position; empty until `ready`. */
    bySlot: computed(() => overlay.value.bySlot),
    summary: computed(() => overlay.value.summary),
  }
}
