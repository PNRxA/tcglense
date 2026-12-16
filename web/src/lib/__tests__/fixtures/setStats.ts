import type { SetStats } from '@/lib/api'

/** A set stats response with every section populated (the set stats lib + panel specs). */
export const fullStats: SetStats = {
  code: 'tst',
  printings: 10,
  cards: 8,
  colors: [
    { key: 'red', count: 3 },
    { key: 'multicolor', count: 2 },
    { key: 'colorless', count: 1 },
    { key: 'land', count: 2 },
  ],
  rarities: [
    { key: 'common', count: 6 },
    { key: 'rare', count: 3 },
    { key: 'unknown', count: 1 },
  ],
  mana_curve: ['0', '1', '2', '3', '4', '5', '6', '7+'].map((key, i) => ({
    key,
    count: i === 2 ? 4 : i === 3 ? 2 : 0,
  })),
  curve_cards: 6,
  average_mana_value: 2.33,
  card_types: [
    { key: 'Creature', count: 5 },
    { key: 'Land', count: 2 },
  ],
  keywords: [
    { key: 'Flying', count: 3 },
    { key: 'First strike', count: 1 },
  ],
  keyword_count: 2,
  reprints: { new_cards: 6, reprints: 2, unknown: 0 },
  artists: [{ name: 'Rebecca Guay', printings: 4 }],
  artist_count: 1,
  uncredited_printings: 0,
  cost: {
    total_usd: '40.00',
    priced: 9,
    unpriced: 1,
    top: [
      {
        id: 'card-1',
        name: 'Dear card',
        collector_number: '7',
        price_usd: '20.00',
        foil: false,
      },
      {
        id: 'card-2',
        name: 'Foil card',
        collector_number: '8',
        price_usd: '8.00',
        foil: true,
      },
    ],
    top_usd: '28.00',
    top_share: 0.7,
  },
}
