import { computed, ref, watch, type Ref } from 'vue'
import type { Card, ScanMatch as ApiScanMatch } from '@/lib/api'
import { usePrintingPicker } from '@/composables/usePrintings'
import { matchPrinting, type VisualRank } from '@/lib/scan/match'
import type { SetHint } from '@/lib/scan/ocr'

// Which printing the tentative match is: every printing of the chosen name (the shared visual
// picker), auto-picked from the OCR'd set line weighed against the visual ranking, overridable
// by the user. Split out of the scan session so the session is the rhythm and this is the pick.

/** How the resolved match is being edited before it's committed. */
export interface ScanMatch {
  /** The visually-matched card name (the "read as" hint shown to the user). */
  ocrName: string
  /** Set/collector hints parsed from the OCR'd bottom strip (printing pre-select). */
  hint: SetHint
  /** Catalog name candidates (the distinct names of the top visual matches) the user
   * can correct the pick to. */
  candidates: string[]
  /** The chosen catalog name (drives the printings query). */
  name: string
  /** How the match started: a capture, or a name picked in the add-by-name box. */
  source?: 'scan' | 'manual'
}

export function useScanPrinting(
  game: Ref<string>,
  match: Ref<ScanMatch | null>,
  candidates: Ref<ApiScanMatch[]>,
  /** Called whenever the selected printing changes (the counts must re-seed). */
  onPrintingChange: () => void,
) {
  const selectedName = ref('')
  const selectedId = ref('')
  // The printing a re-pick gave up while it loads the pages it needs; it comes back if they
  // fail, so a better read never costs the card the printing it already had.
  let fallbackId = ''

  // Every printing of the chosen name (public read, cached — re-scans are instant).
  const printsEnabled = computed(() => selectedName.value.length > 0)
  const printsPicker = usePrintingPicker(game, selectedName, { enabled: printsEnabled })
  const prints = printsPicker.printings

  // The last capture's ranked fingerprint matches, narrowed to printings of the name in
  // play — the signal that decides *which artwork*, since printings of one card share a
  // release date and a name and so come back in an order that says nothing about treatment.
  // Passed to matchPrinting, which weighs it against the OCR'd set line. `candidates` is
  // already nearest-first, and filtering preserves that, so `visualRanks[0]` is the closest.
  const visualRanks = computed<VisualRank[]>(() =>
    candidates.value
      .filter((candidate) => candidate.card.name === selectedName.value)
      .map((candidate) => ({ id: candidate.card.id, distance: candidate.distance })),
  )
  // The closest-ranked printing isn't in the loaded pages yet, so picking now would settle
  // for the best of an arbitrary prefix rather than the printing the camera actually saw.
  // Only the closest one is worth paginating for: the ranking is global, so no later page
  // can hold a nearer printing than one already loaded.
  const awaitingRankedPrinting = computed(() => {
    const closest = visualRanks.value[0]
    return closest !== undefined && !prints.value.some((card) => card.id === closest.id)
  })
  // Both hints are resolved only once the pages they need are loaded. Picking against a
  // partial list could incorrectly fuzzy-match a similar set code while the exact old
  // printing sits beyond the first 200 results.
  const resolvingPrintingHint = computed(
    () =>
      !selectedId.value &&
      (Boolean(match.value?.hint.setCode) || awaitingRankedPrinting.value) &&
      !printsPicker.failed.value &&
      (printsPicker.hasNextPage.value || printsPicker.isFetchingNextPage.value),
  )
  const printsLoading = computed(
    () => printsEnabled.value && (printsPicker.isPending.value || resolvingPrintingHint.value),
  )
  const printsLoadingMore = computed(() => printsPicker.isFetchingNextPage.value)
  const selectedCard = computed<Card | null>(
    () => prints.value.find((card) => card.id === selectedId.value) ?? null,
  )
  // A failed initial/next-page request must not turn an incomplete list into a valid OCR
  // resolution. The user can retry or explicitly choose one of the loaded printings.
  const printsError = computed(
    () =>
      printsEnabled.value &&
      printsPicker.failed.value &&
      !printsPicker.isFetching.value &&
      !printsPicker.isFetchingNextPage.value,
  )

  function applySelectedId(id: string) {
    fallbackId = ''
    if (id === selectedId.value) return
    // A different printing must re-seed off its own baseline.
    onPrintingChange()
    selectedId.value = id
  }

  // Auto-pick a printing once the needed pages have settled: when OCR supplied a set code —
  // or the visual match ranked a printing we haven't loaded yet — load every page before
  // matching, so an old basic-land printing is not hidden beyond 200. Without either signal
  // the newest loaded printing remains the honest default. A manual pick is never overridden.
  watch(
    [
      selectedName,
      selectedId,
      prints,
      visualRanks,
      printsPicker.isPending,
      printsPicker.isFetchingNextPage,
      printsPicker.failed,
    ],
    () => {
      if (
        !selectedName.value ||
        printsPicker.isPending.value ||
        printsPicker.isFetchingNextPage.value ||
        !prints.value.length
      ) {
        return
      }
      // Any printing already chosen — by an earlier auto-pick or by a tap on the candidate
      // strip — stands. Gate on the *id*, not on `selectedCard`: a strip pick can name a
      // printing that isn't in the loaded pages, and reading the resolved card would see
      // null and quietly re-pick over the user's choice. `applySelectedId('')` clears this
      // whenever a genuinely new match (or name) needs resolving.
      if (selectedId.value) return
      if (match.value?.hint.setCode || awaitingRankedPrinting.value) {
        // The hinted printing may still be outside the partial result set after a failed page.
        // Never fall through to `prints[0]`; retry or a deliberate manual pick is required.
        if (printsPicker.failed.value) {
          if (fallbackId) applySelectedId(fallbackId)
          return
        }
        if (printsPicker.hasNextPage.value) {
          void printsPicker.loadMore()
          return
        }
      }
      const picked =
        matchPrinting(prints.value, match.value?.hint ?? {}, visualRanks.value) ?? prints.value[0]
      if (picked) applySelectedId(picked.id)
    },
  )

  /** Weigh the current hint and ranking again for a printing that was auto-picked (the caller
   * vouches for that). Selects nothing new when the answer stands, so the counts stay seeded. */
  function repick() {
    const current = selectedId.value
    if (!current || printsPicker.failed.value) return
    const needsEveryPage = Boolean(match.value?.hint.setCode) || awaitingRankedPrinting.value
    if (needsEveryPage && printsPicker.hasNextPage.value) {
      // The watcher above finishes this once the pages are in.
      applySelectedId('')
      fallbackId = current
      void printsPicker.loadMore()
      return
    }
    const picked = matchPrinting(prints.value, match.value?.hint ?? {}, visualRanks.value)
    if (picked) applySelectedId(picked.id)
  }

  function retry() {
    if (printsPicker.hasNextPage.value) {
      void printsPicker.loadMore()
      return
    }
    void printsPicker.refetch()
  }

  return {
    selectedName,
    selectedId,
    prints,
    printsFilter: printsPicker.filter,
    printsFiltered: printsPicker.filteredPrintings,
    printsTotal: printsPicker.total,
    printsHasMore: printsPicker.hasNextPage,
    printsLoading,
    printsLoadingMore,
    printsError,
    selectedCard,
    applySelectedId,
    repick,
    retry,
    loadMore: () => void printsPicker.loadMore(),
  }
}
