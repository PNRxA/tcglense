import type { RouteLocationRaw } from 'vue-router'
import type { CountNoun } from '@/lib/ownership'

// The holdings landings' insights card: which analytics sections there are, how each is titled,
// and the link that lands with one open.

export const HOLDING_INSIGHTS = ['value', 'movers', 'build'] as const
export type HoldingInsight = (typeof HOLDING_INSIGHTS)[number]

/** The remembered choice: a section, or `''` for a closed card. */
export type OpenInsight = HoldingInsight | ''

export function isHoldingInsight(value: unknown): value is HoldingInsight {
  return (HOLDING_INSIGHTS as readonly unknown[]).includes(value)
}

export function isOpenInsight(value: unknown): value is OpenInsight {
  return value === '' || isHoldingInsight(value)
}

/** A section's title and the shorter one a phone's row has room for. The short label is always
 * part of the full title, which stays the button's accessible name. A wish list is a shopping
 * list, so its wording is cost, not value. */
export function insightLabels(
  insight: HoldingInsight,
  countNoun: CountNoun,
): { title: string; short: string } {
  if (insight === 'movers') return { title: 'Biggest movers', short: 'movers' }
  if (insight === 'build') return { title: 'What can I build?', short: 'build' }
  return countNoun === 'wanted'
    ? { title: 'Where the cost is', short: 'cost' }
    : { title: 'Where the value is', short: 'value' }
}

/** The collection landing with its movers open. `insight` is read once and dropped from the URL. */
export function collectionMoversLocation(game: string): RouteLocationRaw {
  return { path: `/collection/${encodeURIComponent(game)}`, query: { insight: 'movers' } }
}
