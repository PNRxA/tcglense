import { ref } from 'vue'
import type { Card, CollectionQuantities } from '@/lib/api'
import type { ScanCountMode, ScanDestinationInfo, ScanReceipt } from '@/composables/scan/types'

// The scanning session's history: every write it made, newest first, each with the receipt its
// Undo needs and the destination it went to (so an entry stays undoable after the user has
// switched to another destination).

/** A card committed during this session. */
export interface SessionEntry {
  /** Stable per-entry id — the log's v-for key, so the unshift on each new commit doesn't
   * remount every row (an index-based key would). */
  id: number
  card: Card
  /** For a holding: the counts after the write. For a binder or deck: the copies added. */
  quantity: number
  foil_quantity: number
  /** For a holding: the counts before the write. For a binder or deck: zero. */
  previous: CollectionQuantities
  /** How the card got here: the camera, or the page's add-by-name box. The two are labelled
   * apart so "I scanned that" and "I typed that" stay distinguishable. */
  source: 'scan' | 'manual'
  /** Where the write went — the log labels each row with it. */
  destination: ScanDestinationInfo
  mode: ScanCountMode
  receipt: ScanReceipt
}

/** An absolute-count write made outside the scanner — the page's quick-add box — offered to
 * the session log. Structurally what `QuickAddSaved` carries, without this module having to
 * know about the quick-add surface. */
export interface ManualAdd {
  card: Card
  quantity: number
  foil_quantity: number
  previous: CollectionQuantities
}

function sameCounts(a: CollectionQuantities, b: CollectionQuantities): boolean {
  return a.quantity === b.quantity && a.foil_quantity === b.foil_quantity
}

export function useScanLog() {
  const log = ref<SessionEntry[]>([])
  // Monotonic id per committed entry (stable session-log key across each unshift).
  let nextEntryId = 0
  // Which log row the newest add-by-name write landed in, and the baseline that write started
  // from — the burst identity `logManual` folds on. Ids are never reused, so a row that Undo
  // (or a self-cancelling burst) removed can never be matched by a later write.
  let lastManualWrite: { entryId: number; base: CollectionQuantities } | null = null

  function add(entry: Omit<SessionEntry, 'id'>): SessionEntry {
    const row = { ...entry, id: nextEntryId++ }
    log.value.unshift(row)
    return row
  }

  /** Remove by identity, not a click-time index: a concurrent commit can unshift the log
   * while an Undo is in flight. */
  function remove(entry: SessionEntry) {
    const at = log.value.indexOf(entry)
    if (at !== -1) log.value.splice(at, 1)
  }

  /**
   * File a holding write made by the page's add-by-name box. Quick-add is a *burst* surface:
   * three taps on `+` debounce into one write, and a fourth after that save lands is a second
   * write for the same card. Those fold into ONE row rather than stacking, so "undo the Sol
   * Rings I just added" is one tap that restores the count from before the whole burst. Two
   * shapes continue the newest row:
   *
   * - a write that starts where the row's counts currently stand — the next burst; and
   * - a write that starts where the row's *last* write started. Every save in one burst
   *   reports that burst's baseline, so an edit landing mid-save produces two writes from the
   *   same point; matching on the row's own `previous` instead would only ever catch that in
   *   the burst that opened the row.
   *
   * Only a `manual` row of the same holding surface is folded into — a scanned row is its own
   * physical card, so it stays its own undo unit.
   */
  function logManual(
    add_: ManualAdd,
    destination: ScanDestinationInfo,
    surface: 'collection' | 'wishlist',
    game: string,
  ): void {
    if (sameCounts(add_.previous, add_)) return
    const top = log.value[0]
    if (
      top &&
      top.source === 'manual' &&
      top.receipt.kind === 'holdings' &&
      top.receipt.surface === surface &&
      top.card.id === add_.card.id &&
      (sameCounts(top, add_.previous) ||
        (lastManualWrite?.entryId === top.id && sameCounts(lastManualWrite.base, add_.previous)))
    ) {
      top.quantity = add_.quantity
      top.foil_quantity = add_.foil_quantity
      top.receipt.next = { quantity: add_.quantity, foil_quantity: add_.foil_quantity }
      lastManualWrite = { entryId: top.id, base: add_.previous }
      // The burst walked itself back to where it started (added a copy, then removed it):
      // drop the row rather than leave an Undo that restores the counts already shown.
      if (sameCounts(top.previous, top)) {
        log.value.splice(0, 1)
        lastManualWrite = null
      }
      return
    }
    const row = add({
      card: add_.card,
      quantity: add_.quantity,
      foil_quantity: add_.foil_quantity,
      previous: add_.previous,
      source: 'manual',
      destination,
      mode: 'absolute',
      receipt: {
        kind: 'holdings',
        surface,
        game,
        cardId: add_.card.id,
        previous: { ...add_.previous },
        next: { quantity: add_.quantity, foil_quantity: add_.foil_quantity },
      },
    })
    lastManualWrite = { entryId: row.id, base: add_.previous }
  }

  return { log, add, remove, logManual }
}
