import { computed, ref, type Ref } from 'vue'
import type { CollectionQuantities } from '@/lib/api'
import { useCollectionEntryQuery } from '@/composables/useCollection'
import { useWishlistEntryQuery } from '@/composables/useWishlist'
import { useDeckQuery } from '@/composables/useDecks'
import { useScanBinderQuery } from '@/composables/scan/binderScanQueries'
import { useHoldingsScanWriter } from '@/composables/scan/holdingsWriter'
import { useBinderScanWriter } from '@/composables/scan/binderWriter'
import { useDeckScanWriter, type DeckSectionChoice } from '@/composables/scan/deckWriter'
import type { ScanDestinationKey } from '@/lib/scanDestination'
import type {
  ScanDestinationInfo,
  ScanReceipt,
  ScanUndoResult,
  ScanWriter,
} from '@/composables/scan/types'

// Every scan destination's writer, built once at setup (they are all composables), with the
// active one picked off the destination key — plus the baseline the panel seeds from (the
// holding's counts for the twin surfaces, nothing for a binder or deck) and the destination's
// own detail (a binder's name, linked flag and gaps; a deck's name and sections). Undo
// dispatches on the receipt, never on the active destination, so an entry logged before a
// destination switch is still undone in the place it went to.

const ZERO: CollectionQuantities = { quantity: 0, foil_quantity: 0 }

/** A twin surface as the page shows it — fixed wording, needing no loaded detail. */
export function holdingsDestinationInfo(surface: 'collection' | 'wishlist'): ScanDestinationInfo {
  return surface === 'collection'
    ? { key: { kind: 'collection' }, name: 'Collection', phrase: 'your collection' }
    : { key: { kind: 'wishlist' }, name: 'Wish list', phrase: 'your wish list' }
}

export function useScanTargets(
  game: Ref<string>,
  key: Ref<ScanDestinationKey>,
  selectedId: Ref<string>,
) {
  /** The deck section a deck destination files into (`'auto'` = by card type). */
  const deckSection = ref<DeckSectionChoice>('auto')

  const binderId = computed(() => (key.value.kind === 'binder' ? key.value.binderId : 0))
  const deckId = computed(() => (key.value.kind === 'deck' ? key.value.deckId : 0))
  const gapsOnly = computed(() => key.value.kind === 'binder' && key.value.gapsOnly)

  const binderQuery = useScanBinderQuery(
    game,
    binderId,
    computed(() => key.value.kind === 'binder'),
  )
  const deckQuery = useDeckQuery(
    game,
    deckId,
    computed(() => key.value.kind === 'deck' && deckId.value > 0),
  )
  const binder = computed(() =>
    binderQuery.data.value?.id === binderId.value ? binderQuery.data.value : undefined,
  )
  const deck = computed(() =>
    deckQuery.data.value?.id === deckId.value ? deckQuery.data.value : undefined,
  )
  const binderName = computed(() => binder.value?.name ?? 'the binder')
  const deckName = computed(() => deck.value?.name ?? 'the deck')

  const collection = useHoldingsScanWriter('collection', game)
  const wishlist = useHoldingsScanWriter('wishlist', game)
  const binderWriter = useBinderScanWriter(game, binderId, gapsOnly, binderName)
  const deckWriter = useDeckScanWriter(game, deckId, deckSection, deckName)

  const writer = computed<ScanWriter>(() => {
    switch (key.value.kind) {
      case 'collection':
        return collection.writer
      case 'wishlist':
        return wishlist.writer
      case 'binder':
        return binderWriter.writer
      case 'deck':
        return deckWriter.writer
    }
  })

  // The absolute baseline: the selected printing's holding on the active twin surface
  // (refetched on each switch so an absolute write never seeds off a stale count).
  const collectionEntry = useCollectionEntryQuery(game, selectedId, {
    enabled: computed(() => selectedId.value.length > 0 && key.value.kind === 'collection'),
    staleTime: 0,
  })
  const wishlistEntry = useWishlistEntryQuery(game, selectedId, {
    enabled: computed(() => selectedId.value.length > 0 && key.value.kind === 'wishlist'),
    staleTime: 0,
  })
  const entry = computed(() => {
    if (key.value.kind === 'collection') return collectionEntry
    if (key.value.kind === 'wishlist') return wishlistEntry
    return null
  })
  const baseline = computed<CollectionQuantities>(() => entry.value?.data.value ?? ZERO)
  const baselineReady = computed(() => {
    if (!selectedId.value) return false
    const query = entry.value
    if (!query) return true
    return query.isSuccess.value && !query.isFetching.value
  })
  // A terminal failure fetching the current printing's holding. Surfaced (with a retry) so a
  // transient error doesn't silently soft-lock the loop.
  const baselineError = computed(() => {
    const query = entry.value
    return selectedId.value.length > 0 && !!query && query.isError.value && !query.isFetching.value
  })
  function retryBaseline() {
    void entry.value?.refetch()
  }

  const info = computed<ScanDestinationInfo>(() => {
    const k = key.value
    switch (k.kind) {
      case 'collection':
      case 'wishlist':
        return holdingsDestinationInfo(k.kind)
      case 'binder':
        return { key: k, name: binder.value?.name ?? 'Binder', phrase: binderName.value }
      case 'deck':
        return { key: k, name: deck.value?.name ?? 'Deck', phrase: deckName.value }
    }
  })

  function undo(receipt: ScanReceipt): Promise<ScanUndoResult> {
    switch (receipt.kind) {
      case 'holdings':
        return (receipt.surface === 'collection' ? collection : wishlist).undo(receipt)
      case 'binder':
        return binderWriter.undo(receipt)
      case 'deck':
        return deckWriter.undo(receipt)
    }
  }

  const pending = computed(
    () =>
      collection.pending.value ||
      wishlist.pending.value ||
      binderWriter.pending.value ||
      deckWriter.pending.value,
  )

  return {
    writer,
    info,
    baseline,
    baselineReady,
    baselineError,
    retryBaseline,
    undo,
    pending,
    deckSection,
    binder,
    deck,
  }
}
