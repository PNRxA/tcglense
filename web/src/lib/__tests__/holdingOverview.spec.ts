import { describe, expect, it } from 'vitest'
import type { CollectionSet, CollectionSummary, ProductHoldingSummary } from '@/lib/api'
import { BULK_STAT_KEY, leadingSets, overviewStats } from '@/lib/holdingOverview'

const formatUsd = (raw: string | null | undefined) => (raw == null ? null : `$${raw}`)
const cards = {
  unique_cards: 80,
  total_cards: 1216,
  total_value_usd: '100.00',
  bulk_value_usd: '5.00',
} as CollectionSummary
const products: ProductHoldingSummary = {
  unique_products: 2,
  total_products: 5,
  total_value_usd: '12.50',
}
const noCards = { unique_cards: 0, total_cards: 0, total_value_usd: null } as CollectionSummary
const noProducts = { unique_products: 0, total_products: 0, total_value_usd: null }

function values(input: Partial<Parameters<typeof overviewStats>[0]>) {
  const stats = overviewStats({ cards, products, formatUsd, withBulk: true, ...input })
  return Object.fromEntries(stats.map((stat) => [stat.label, stat.value]))
}

describe('overviewStats', () => {
  it('states both kinds with their own counts and values', () => {
    expect(values({})).toEqual({
      'Unique cards': '80',
      'Total copies': (1216).toLocaleString(),
      'Bulk value': '$5.00',
      'Cards value': '$100.00',
      'Sealed value': '$12.50',
      'Unique products': '2',
      'Total products': '5',
    })
  })

  it('leaves out a kind that is not held, and the value that would repeat the headline', () => {
    expect(Object.keys(values({ products: noProducts }))).toEqual([
      'Unique cards',
      'Total copies',
      'Bulk value',
    ])
    expect(Object.keys(values({ cards: noCards }))).toEqual(['Unique products', 'Total products'])
  })

  it('gives a wish list no bulk slice', () => {
    expect(values({ withBulk: false })).not.toHaveProperty('Bulk value')
  })

  it('keys the bulk stat, passes unpriced values as null, and carries the movements', () => {
    const change = { text: '+$1', pctText: null, direction: 'up', window: 'week', asOf: null }
    const stats = overviewStats({
      cards: { ...cards, total_value_usd: null },
      products,
      formatUsd,
      withBulk: true,
      sealedChange: change as never,
      changePending: true,
    })
    expect(stats.find((stat) => stat.key === BULK_STAT_KEY)?.label).toBe('Bulk value')
    expect(stats.find((stat) => stat.label === 'Cards value')).toMatchObject({
      value: null,
      changePending: true,
    })
    expect(stats.find((stat) => stat.label === 'Sealed value')?.change).toBe(change)
  })
})

describe('leadingSets', () => {
  const set = (code: string, owned: number, size: number, value: string | null) =>
    ({
      code,
      name: code.toUpperCase(),
      owned_cards: owned,
      card_count: size,
      owned_value_usd: value,
    }) as CollectionSet
  const sets = [set('a', 3, 6, '90.00'), set('b', 40, 80, '10.00'), set('c', 7, 5, null)]

  it('ranks a collection by cards owned and measures each set against its size', () => {
    const rows = leadingSets(sets, 'owned', formatUsd, 2)
    expect(rows.map((row) => [row.code, row.detail, row.percent])).toEqual([
      ['b', '40 / 80', 50],
      // More held than the provider's stored count: clamped, as the set tiles are.
      ['c', '5 / 5', 100],
    ])
  })

  it('ranks a wish list by cost and measures each set against the whole list', () => {
    const rows = leadingSets(sets, 'wanted', formatUsd, 6)
    expect(rows.map((row) => [row.code, row.detail, row.value, row.percent])).toEqual([
      ['a', '3 cards', '$90.00', 90],
      ['b', '40 cards', '$10.00', 10],
      ['c', '7 cards', null, 0],
    ])
  })
})
