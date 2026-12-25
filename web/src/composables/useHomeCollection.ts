import { computed, type Ref } from 'vue'
import {
  useCollectionProductSummaryQuery,
  useCollectionSummaryQuery,
  useCollectionValueChangeQuery,
} from '@/composables/useCollection'
import { useCollectionVisibilityQuery } from '@/composables/useCollectionVisibility'
import { useCurrency } from '@/composables/useCurrency'
import type { MoverWindow } from '@/lib/api'
import { sumUsd } from '@/lib/money'
import { persistedRef } from '@/lib/persistedRef'
import { DEFAULT_CHANGE_WINDOW, describeValueChange, isChangeWindow } from '@/lib/valueChange'

/**
 * What Home needs to know about one game's collection: its value (cards and sealed together),
 * that value's movement, a few counts, and whether there is anything in it at all — which
 * decides between the analytics and the get-started card.
 *
 * Every read is the collection landing's own (same hooks, same keys), so the two pages share one
 * cache entry each and a holdings write refreshes both. The change window is the landing's stored
 * preference too. The analytics reads wait until something is known to be held: they are
 * rate-limited, and an empty collection has nothing to analyse.
 */
export function useHomeCollection(game: Ref<string>) {
  const money = useCurrency()
  const cardsQuery = useCollectionSummaryQuery(game)
  const productsQuery = useCollectionProductSummaryQuery(game)
  const cards = computed(() => cardsQuery.data.value)
  const products = computed(() => productsQuery.data.value)

  // Both kinds or neither: a total missing one of them would be a wrong number, not a partial one.
  const loaded = computed(() => cards.value !== undefined && products.value !== undefined)
  const failed = computed(
    () =>
      (!cards.value && cardsQuery.isError.value) ||
      (!products.value && productsQuery.isError.value),
  )
  const pending = computed(() => !loaded.value && !failed.value)
  const holds = computed(
    () => (cards.value?.unique_cards ?? 0) + (products.value?.unique_products ?? 0) > 0,
  )
  const isEmpty = computed(() => loaded.value && !holds.value)

  const changeWindow = persistedRef<MoverWindow>(
    'tcglense_collection_change_window',
    DEFAULT_CHANGE_WINDOW,
    isChangeWindow,
  )
  const changeQuery = useCollectionValueChangeQuery(game, changeWindow, { enabled: holds })
  const change = computed(() =>
    loaded.value
      ? describeValueChange(changeQuery.data.value?.total, money.formatUsd, changeWindow.value)
      : null,
  )
  const changePending = computed(() => changeQuery.isPending.value)

  const totalValue = computed(() =>
    money.formatUsd(sumUsd(cards.value?.total_value_usd, products.value?.total_value_usd)),
  )
  const stats = computed(() => [
    { label: 'Cards', value: cards.value?.total_cards.toLocaleString() },
    { label: 'Unique cards', value: cards.value?.unique_cards.toLocaleString() },
    { label: 'Sealed products', value: products.value?.total_products.toLocaleString() },
    { label: 'Bulk value', value: money.formatUsd(cards.value?.bulk_value_usd) },
  ])

  // The owner's "show value chart" / "show movers" choices hold here as on the landing. Shown
  // until known otherwise, like there.
  const visibility = useCollectionVisibilityQuery(game)
  const showChart = computed(() => visibility.data.value?.show_value_chart ?? true)
  const showMovers = computed(() => visibility.data.value?.show_movers ?? true)

  function retry() {
    if (cardsQuery.isError.value) void cardsQuery.refetch()
    if (productsQuery.isError.value) void productsQuery.refetch()
  }

  return {
    pending,
    failed,
    isEmpty,
    totalValue,
    change,
    changePending,
    changeWindow,
    stats,
    showChart,
    showMovers,
    retry,
  }
}
