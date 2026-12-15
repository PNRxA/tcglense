import { computed, ref, type Ref } from 'vue'
import { keepPreviousData, useQuery } from '@tanstack/vue-query'
import { useCollectionQuery } from '@/composables/useCollection'
import { useDebounced } from '@/composables/useDebounced'
import { previewCards, type Card } from '@/lib/api'

// The binder card picker's search, over one of two existing reads — never a hand-rolled one:
//  * `collection` — the collection's own listing (`useCollectionQuery`, the same Scryfall-style
//    `q` the collection grid takes), so each hit carries the copies owned;
//  * `all` — the catalog's `/cards/preview` (the first rows of a card search, no count).

export type BinderPickerSource = 'collection' | 'all'

export interface BinderPickerHit {
  card: Card
  /** Copies held, in `collection` mode only. */
  owned: { quantity: number; foil: number } | null
}

/** Catalog hits per search — the preview endpoint's cap. */
export const ALL_CARDS_LIMIT = 24

export function useBinderCardSearch(
  game: Ref<string>,
  source: Ref<BinderPickerSource>,
  term: Ref<string>,
  enabled: Ref<boolean>,
) {
  const debounced = useDebounced(() => term.value.trim(), 250)

  const collectionOn = computed(() => enabled.value && source.value === 'collection')
  const collection = useCollectionQuery(game, ref(1), debounced, ref('name:asc'), undefined, {
    enabled: collectionOn,
  })

  // The catalog needs something to search for; two characters keeps a lone letter from
  // fetching the whole alphabet's first page.
  const allOn = computed(
    () => enabled.value && source.value === 'all' && debounced.value.length >= 2,
  )
  const all = useQuery({
    queryKey: ['binder-picker-cards', game, debounced],
    queryFn: ({ signal }) =>
      previewCards(game.value, { q: debounced.value, limit: ALL_CARDS_LIMIT }, signal),
    enabled: allOn,
    placeholderData: keepPreviousData,
    staleTime: 60_000,
  })

  const hits = computed<BinderPickerHit[]>(() => {
    if (source.value === 'collection') {
      return (collection.data.value?.data ?? []).map((entry) => ({
        card: entry.card,
        owned: { quantity: entry.quantity, foil: entry.foil_quantity },
      }))
    }
    if (!allOn.value) return []
    return (all.data.value?.data ?? []).map((card) => ({ card, owned: null }))
  })

  const pending = computed(() =>
    source.value === 'collection'
      ? collection.isPending.value && collectionOn.value
      : allOn.value && all.isPending.value,
  )
  const failed = computed(() =>
    source.value === 'collection' ? collection.isError.value : all.isError.value,
  )
  /** How many of your cards match, beyond the page shown (collection mode). */
  const total = computed(() =>
    source.value === 'collection' ? (collection.data.value?.total ?? 0) : null,
  )

  return { hits, pending, failed, total, debounced }
}
