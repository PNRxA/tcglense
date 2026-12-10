import { defineStore } from 'pinia'
import { DEFAULT_DECK_VIEW_MODE, isDeckViewMode, type DeckViewMode } from '@/lib/deckView'
import { DEFAULT_NEED_DEMAND, isNeedDemand } from '@/lib/neededDemand'
import { persistedBoolRef, persistedRef } from '@/lib/persistedRef'
import type { NeedDemand } from '@/lib/api'

// How the deck pages render their card lists (issue #570) — images, a compact list, or
// plain text. A personal display preference like the card size, so it lives in
// localStorage and applies to every deck page, not in the URL like per-list state.
const STORAGE_KEY = 'tcglense_deck_view_mode'

// Whether the deck page's overview strip is opened out into the full analysis stack
// (`components/decks/DeckOverview.vue`). Collapsed by default: the page's subject is the
// card list, and a dozen panels stood between the header and it. Persisted, unlike the
// panels' own per-mount disclosures, because this is a page-layout choice rather than a
// per-deck question — someone who wants the whole picture shouldn't re-open it on every deck.
const OVERVIEW_KEY = 'tcglense_deck_overview_expanded'

// How the "cards needed" reads add up decks that run the same card (issue #762): enough for
// every deck at once, or only the hungriest deck's demand for a player who moves cards
// between decks. Persisted, unlike the list's per-visit card/printing toggle, because it
// describes how the player keeps their cards — and every needed read follows it (the list,
// its buy list, the deck page's "to finish" line), so the number on a deck and the list it
// links to agree.
const NEED_DEMAND_KEY = 'tcglense_deck_need_demand'

export const useDeckViewStore = defineStore('deckView', () => {
  const mode = persistedRef<DeckViewMode>(STORAGE_KEY, DEFAULT_DECK_VIEW_MODE, isDeckViewMode)

  const overviewExpanded = persistedBoolRef(OVERVIEW_KEY, false)

  const needDemand = persistedRef<NeedDemand>(NEED_DEMAND_KEY, DEFAULT_NEED_DEMAND, isNeedDemand)

  function setMode(next: DeckViewMode) {
    mode.value = next
  }

  function setOverviewExpanded(next: boolean) {
    overviewExpanded.value = next
  }

  function setNeedDemand(next: NeedDemand) {
    needDemand.value = next
  }

  return {
    mode,
    setMode,
    overviewExpanded,
    setOverviewExpanded,
    needDemand,
    setNeedDemand,
  }
})
