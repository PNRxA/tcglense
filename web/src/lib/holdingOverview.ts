import type { CollectionSet, CollectionSummary, ProductHoldingSummary } from '@/lib/api'
import type { CountNoun } from '@/lib/ownership'
import type { StatItem } from '@/components/shared/HoldingStatList.vue'
import type { StatChange } from '@/lib/valueChange'

// The pure half of the holdings landings' overview (components/holdings/HoldingOverview.vue and
// HoldingSetProgress.vue): which figures the card shows, and which sets lead the panel beside it.
// The collection, the wish list and both public mirrors read the same two functions.

/** The stat the overview hangs the bulk-threshold cog on. */
export const BULK_STAT_KEY = 'bulk-value'

type FormatUsd = (raw: string | null | undefined) => string | null

export interface OverviewInput {
  cards: CollectionSummary | undefined
  products: ProductHoldingSummary | undefined
  formatUsd: FormatUsd
  /** The collection shows its bulk slice; a wish list (a shopping list) never does. */
  withBulk: boolean
  cardsChange?: StatChange | null
  sealedChange?: StatChange | null
  /** The movements are on their way (see `StatItem.changePending`). */
  changePending?: boolean
}

/**
 * The figures under the headline value: each held kind's distinct and total counts, the bulk
 * slice (cards only: a sealed summary carries none), and each kind's own value — the last only
 * when both kinds are held, since with one it would repeat the headline. A `null` value makes
 * HoldingStatList drop that stat.
 */
export function overviewStats(input: OverviewInput): StatItem[] {
  const { cards, products, formatUsd } = input
  const hasCards = (cards?.unique_cards ?? 0) > 0
  const hasProducts = (products?.unique_products ?? 0) > 0
  const stats: StatItem[] = []
  if (cards && hasCards) {
    stats.push(
      { label: 'Unique cards', value: cards.unique_cards.toLocaleString() },
      { label: 'Total copies', value: cards.total_cards.toLocaleString() },
    )
    if (input.withBulk) {
      stats.push({
        key: BULK_STAT_KEY,
        label: 'Bulk value',
        value: formatUsd(cards.bulk_value_usd),
      })
    }
  }
  if (hasCards && hasProducts) {
    stats.push(
      {
        label: 'Cards value',
        value: formatUsd(cards?.total_value_usd),
        change: input.cardsChange,
        changePending: input.changePending,
      },
      {
        label: 'Sealed value',
        value: formatUsd(products?.total_value_usd),
        change: input.sealedChange,
        changePending: input.changePending,
      },
    )
  }
  if (products && hasProducts) {
    stats.push(
      { label: 'Unique products', value: products.unique_products.toLocaleString() },
      { label: 'Total products', value: products.total_products.toLocaleString() },
    )
  }
  return stats
}

export interface LeadingSet {
  code: string
  name: string
  /** "49 / 81" (owned) or "13 cards" (wanted). */
  detail: string
  value: string | null
  /** The bar's fill, 0–100: how much of the set is owned, or the set's share of the total cost. */
  percent: number
}

/** What the held cards of a set are worth, as a number to rank by (nothing priced counts as 0). */
export function setValue(set: CollectionSet): number {
  return Number(set.owned_value_usd ?? 0) || 0
}

/** A collection's own order: most cards owned first, then the more valuable set. */
export function byCardsOwned(a: CollectionSet, b: CollectionSet): number {
  return b.owned_cards - a.owned_cards || setValue(b) - setValue(a)
}

function toRow(
  set: CollectionSet,
  detail: string,
  share: number,
  formatUsd: FormatUsd,
): LeadingSet {
  return {
    code: set.code,
    name: set.name,
    detail,
    value: formatUsd(set.owned_value_usd),
    percent: Math.min(100, Math.max(0, share * 100)),
  }
}

/** One set of a collection, measured against its own size (more held than the provider's stored
 * count is clamped to it, as the set tiles do). */
export function ownedSetRow(set: CollectionSet, formatUsd: FormatUsd): LeadingSet {
  const owned = Math.min(set.owned_cards, set.card_count).toLocaleString()
  return toRow(
    set,
    `${owned} / ${set.card_count.toLocaleString()}`,
    set.card_count > 0 ? set.owned_cards / set.card_count : 0,
    formatUsd,
  )
}

/** One set of a wish list, measured by its share of what the whole list costs. */
function wantedSetRow(set: CollectionSet, total: number, formatUsd: FormatUsd): LeadingSet {
  return toRow(
    set,
    `${set.owned_cards.toLocaleString()} ${set.owned_cards === 1 ? 'card' : 'cards'}`,
    total > 0 ? setValue(set) / total : 0,
    formatUsd,
  )
}

/**
 * The sets that lead the strip under the value. A collection ranks by cards owned and measures
 * each set against its own size; a wish list, where completing a set isn't the point, ranks by
 * what the wanted cards cost and measures each set against the whole list.
 */
export function leadingSets(
  sets: readonly CollectionSet[],
  noun: CountNoun,
  formatUsd: FormatUsd,
  limit: number,
): LeadingSet[] {
  if (noun !== 'wanted') {
    return [...sets]
      .sort(byCardsOwned)
      .slice(0, limit)
      .map((set) => ownedSetRow(set, formatUsd))
  }
  const total = sets.reduce((sum, set) => sum + setValue(set), 0)
  return [...sets]
    .sort((a, b) => setValue(b) - setValue(a) || b.owned_cards - a.owned_cards)
    .slice(0, limit)
    .map((set) => wantedSetRow(set, total, formatUsd))
}
