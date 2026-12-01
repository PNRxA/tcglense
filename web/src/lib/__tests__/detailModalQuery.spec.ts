import { describe, expect, it } from 'vitest'
import { PRODUCT_MODAL_OWNED_KEYS, stripDetailModalQuery } from '@/lib/detailModalQuery'

describe('stripDetailModalQuery', () => {
  it('drops the card/product ids, the origin marker and the product modal keys', () => {
    expect(
      stripDetailModalQuery(
        {
          q: 'bolt',
          page: '2',
          card: 'c1',
          product: '9',
          openedFrom: 'card:c0',
          pq: 'x',
          psort: 'name:asc',
          ppack: '1',
          pcopies: '2',
        },
        { game: 'mtg' },
      ),
    ).toEqual({ q: 'bolt', page: '2' })
  })

  it('names the product modal keys the shell is handed as ownedKeys', () => {
    expect([...PRODUCT_MODAL_OWNED_KEYS].sort()).toEqual(['pcopies', 'ppack', 'pq', 'psort'])
  })

  it("keeps the full product page's own plain search/opener keys", () => {
    const query = { q: 't:creature', sort: 'name:asc', pack: '7', copies: '3' }
    expect(stripDetailModalQuery({ ...query, card: 'c1' }, { game: 'mtg', id: '9' })).toEqual(query)
  })

  it('drops ?game= only on a route without a :game param', () => {
    expect(stripDetailModalQuery({ game: 'mtg', card: 'c1' }, { handle: 'h', id: '7' })).toEqual({})
    expect(stripDetailModalQuery({ game: 'x' }, { game: 'mtg' })).toEqual({ game: 'x' })
  })

  it('does not mutate its input', () => {
    const query = { card: 'c1' }
    stripDetailModalQuery(query, {})
    expect(query).toEqual({ card: 'c1' })
  })
})
