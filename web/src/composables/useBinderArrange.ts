import { computed, onBeforeUnmount, onMounted, ref, type Ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { useArrangeBinderMutation } from '@/composables/binderQueries'
import { ApiError, type ArrangeBinderRequest, type BinderDetail } from '@/lib/api'
import {
  arrangeNotice,
  arrangeOccupancy,
  blockLanding,
  emptyPocketCount,
  furthestBlockLanding,
  furthestShiftLanding,
  removeConfirmTitle,
  shiftLanding,
  sortedPositions,
  summarize,
  toggleSelection,
  togglePageSelection,
  type ArrangeCounts,
  type ArrangeNoticeKind,
  type SlotLanding,
} from '@/lib/binderArrange'
import { pageOf, pageQueryValue, slotName } from '@/lib/binderPages'
import { overlayOpen } from '@/lib/playDom'

// The owner's binder rearranging engine, over the one `arrange` write: rearrange mode (select
// pockets — a click toggles, Shift-click adds the run from the last one clicked, across pages —
// then move the block, remove it with or without closing up, or close every empty pocket), the
// pocket menu's single-pocket shortcuts ("Shift from here…", "Add an empty pocket here",
// "Remove/Clear and close up"), the landing spots while a target is being picked, the
// confirmations, and the notice/error lines. It sends intent only — the op and the positions
// picked — never a layout of its own (`lib/binderArrange.ts` is the slot arithmetic and the
// wording; the landing spots there are affordance, the server still decides). Page slots only:
// the cover is not part of the page order.

/** A landing spot being picked: where "Shift from here…" goes, or where the selected block's
 * first pocket lands. */
export type ArrangeTarget = { kind: 'shift'; from: number } | { kind: 'block' }

/** A confirmation on show: a removal (with or without closing up) or "Close empty pockets". */
export type ArrangeConfirm = { kind: 'remove'; closeUp: boolean } | { kind: 'compact' }

export interface BinderArrangeOptions {
  /** Called when rearranging starts (the mode, or a shift target): the page ends a single-card
   * move in progress. */
  onStart?: () => void
}

export function useBinderArrange(
  game: Ref<string>,
  binder: Ref<BinderDetail | undefined>,
  options: BinderArrangeOptions = {},
) {
  const route = useRoute()
  const router = useRouter()
  const mutation = useArrangeBinderMutation()

  const occupancy = computed(() => arrangeOccupancy(binder.value ?? { slots: [], reserved: [] }))

  /** Rearrange mode is on. */
  const active = ref(false)
  const selected = ref<ReadonlySet<number>>(new Set())
  const anchor = ref<number | null>(null)
  const target = ref<ArrangeTarget | null>(null)
  const confirm = ref<ArrangeConfirm | null>(null)
  const notice = ref('')
  const error = ref('')

  const selection = computed(() => sortedPositions(selected.value))
  const summary = computed(() => summarize(occupancy.value, selection.value))
  /** Empty pockets "Close empty pockets" would close (0 = nothing to close). */
  const emptyCount = computed(() => emptyPocketCount(occupancy.value))

  function clearSelection() {
    selected.value = new Set()
    anchor.value = null
  }
  /** Entering or leaving ends what the last rearrangement said: an old line never outlives it. */
  function clearMessages() {
    notice.value = ''
    error.value = ''
  }
  function enter() {
    options.onStart?.()
    target.value = null
    confirm.value = null
    clearSelection()
    clearMessages()
    active.value = true
  }
  function leave() {
    active.value = false
    target.value = null
    confirm.value = null
    clearSelection()
    clearMessages()
  }
  function toggleMode() {
    if (active.value) leave()
    else enter()
  }

  /** A click on a page pocket in rearrange mode (`range`: Shift was held). */
  function toggle(position: number, range = false) {
    if (!active.value || target.value) return
    selected.value = toggleSelection(selected.value, position, anchor.value, range)
    anchor.value = position
  }
  /** "Select page": the pockets on show join the selection (or leave it, all being in). */
  function selectPage(positions: readonly number[]) {
    if (!active.value) return
    selected.value = togglePageSelection(selected.value, positions)
  }

  // ----- Target picking -----
  function startBlockMove() {
    if (!active.value || selected.value.size === 0) return
    error.value = ''
    target.value = { kind: 'block' }
  }
  function startShift(from: number) {
    if (from < 0) return
    options.onStart?.()
    error.value = ''
    target.value = { kind: 'shift', from }
  }
  function cancelTarget() {
    target.value = null
  }
  /** The furthest page slot the target being picked may land on (none = no target): the pages
   * up to it stay reachable while picking, so a far landing is one turn away, not several. */
  const reach = computed(() => {
    const t = target.value
    if (!t) return null
    if (t.kind === 'shift') return furthestShiftLanding(occupancy.value, t.from)
    return furthestBlockLanding(selected.value.size)
  })
  /** The landing spot `position` offers for the target being picked, if any. */
  function landingAt(position: number): SlotLanding | null {
    const t = target.value
    if (!t) return null
    if (t.kind === 'shift') return shiftLanding(occupancy.value, t.from, position)
    return blockLanding(selected.value.size, position)
  }
  async function land(to: number) {
    const t = target.value
    if (!t || !landingAt(to)) return
    target.value = null
    if (t.kind === 'shift') {
      await run({ op: 'shift', from: t.from, to }, 'shift')
      return
    }
    const ok = await run({ op: 'move', positions: selection.value, to }, 'move')
    if (!ok) return
    clearSelection()
    turnTo(to)
  }

  /** Open the page (spread) a page slot sits on. */
  function turnTo(position: number) {
    const b = binder.value
    if (!b) return
    const page = pageQueryValue(pageOf(position, b.rows, b.cols), b.cover_slots)
    void router.replace({ query: { ...route.query, page } })
  }

  // ----- Writes -----
  async function run(
    body: ArrangeBinderRequest,
    kind: ArrangeNoticeKind,
    extra: { closedUp?: number; closed?: number; text?: (res: ArrangeCounts) => string } = {},
  ): Promise<boolean> {
    const current = binder.value
    if (!current || mutation.isPending.value) return false
    error.value = ''
    notice.value = ''
    try {
      const res = await mutation.mutateAsync({ game: game.value, binderId: current.id, body })
      notice.value = extra.text ? extra.text(res) : arrangeNotice(kind, res, extra)
      return true
    } catch (e) {
      error.value = e instanceof ApiError ? e.message : 'Could not rearrange the binder.'
      return false
    }
  }

  /** "Remove" / "Remove & close up" on the selection — confirmed first when it deletes more
   * than one card. */
  function requestRemove(closeUp: boolean) {
    if (selected.value.size === 0) return
    if (removeConfirmTitle(summary.value)) confirm.value = { kind: 'remove', closeUp }
    else void removeSelection(closeUp)
  }
  async function removeSelection(closeUp: boolean) {
    const positions = selection.value
    if (positions.length === 0) return
    const ok = await run({ op: 'remove', positions, close_up: closeUp }, 'remove', {
      closedUp: closeUp ? positions.length : 0,
    })
    confirm.value = null
    if (ok) clearSelection()
  }
  /** "Close empty pockets" — always confirmed. */
  function requestCompact() {
    if (emptyCount.value > 0) confirm.value = { kind: 'compact' }
  }
  async function compact() {
    const closed = emptyCount.value
    const ok = await run({ op: 'compact', from: 0 }, 'compact', { closed })
    confirm.value = null
    if (ok) clearSelection()
  }
  /** The confirmation dialog's "yes". */
  async function confirmPending() {
    const c = confirm.value
    if (!c) return
    if (c.kind === 'compact') await compact()
    else await removeSelection(c.closeUp)
  }
  function cancelConfirm() {
    confirm.value = null
  }

  // ----- Single-pocket shortcuts (the pocket menu) -----
  /** "Add an empty pocket here": this pocket and everything after it move along one. */
  function insertPocketAt(position: number) {
    return run({ op: 'shift', from: position, to: position + 1 }, 'shift', {
      text: () => `Added an empty pocket at ${slotName(position)}.`,
    })
  }
  /** "Remove and close up" / "Clear and close up": empty it and close the pocket. */
  function closeUpAt(position: number) {
    return run({ op: 'remove', positions: [position], close_up: true }, 'remove', {
      closedUp: 1,
    })
  }

  // Escape backs out one step: target picking first, then the mode.
  function onKey(event: KeyboardEvent) {
    if (event.key !== 'Escape' || overlayOpen()) return
    if (target.value) cancelTarget()
    else if (active.value) leave()
  }
  onMounted(() => window.addEventListener('keydown', onKey))
  onBeforeUnmount(() => window.removeEventListener('keydown', onKey))

  return {
    active,
    selected,
    selection,
    summary,
    emptyCount,
    target,
    reach,
    confirm,
    notice,
    error,
    busy: mutation.isPending,
    enter,
    leave,
    toggleMode,
    toggle,
    selectPage,
    clearSelection,
    startBlockMove,
    startShift,
    cancelTarget,
    landingAt,
    land,
    requestRemove,
    requestCompact,
    confirmPending,
    cancelConfirm,
    insertPocketAt,
    closeUpAt,
  }
}
