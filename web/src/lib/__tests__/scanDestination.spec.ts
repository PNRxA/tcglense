import { describe, expect, it } from 'vitest'
import {
  formatScanDestination,
  parseScanDestination,
  sameScanTarget,
  scanRoute,
  type ScanDestinationKey,
} from '@/lib/scanDestination'

describe('parseScanDestination', () => {
  it.each<[string, ScanDestinationKey]>([
    ['collection', { kind: 'collection' }],
    ['wishlist', { kind: 'wishlist' }],
    ['binder:12', { kind: 'binder', binderId: 12, gapsOnly: false }],
    ['binder:12:gaps', { kind: 'binder', binderId: 12, gapsOnly: true }],
    ['deck:7', { kind: 'deck', deckId: 7 }],
    [' deck:7 ', { kind: 'deck', deckId: 7 }],
  ])('reads %j', (raw, expected) => {
    expect(parseScanDestination(raw)).toEqual(expected)
  })

  it.each([
    '',
    'binder',
    'binder:',
    'binder:0',
    'binder:-3',
    'binder:1.5',
    'binder:abc',
    'binder:12:all',
    'binder:12:gaps:x',
    'deck:7:gaps',
    'deck:007',
    'deck:99999999999999999999',
    'wishlist:1',
    'Collection',
    'set:neo',
  ])('falls back to the collection for %j', (raw) => {
    expect(parseScanDestination(raw)).toEqual({ kind: 'collection' })
  })

  it('falls back to the collection for a missing or non-string value', () => {
    expect(parseScanDestination(undefined)).toEqual({ kind: 'collection' })
    expect(parseScanDestination(null)).toEqual({ kind: 'collection' })
    expect(parseScanDestination(12)).toEqual({ kind: 'collection' })
  })

  it('takes the first of a repeated query param', () => {
    expect(parseScanDestination(['deck:3', 'wishlist'])).toEqual({ kind: 'deck', deckId: 3 })
  })
})

describe('formatScanDestination', () => {
  it.each<ScanDestinationKey>([
    { kind: 'collection' },
    { kind: 'wishlist' },
    { kind: 'binder', binderId: 4, gapsOnly: false },
    { kind: 'binder', binderId: 4, gapsOnly: true },
    { kind: 'deck', deckId: 9 },
  ])('round-trips %j', (key) => {
    expect(parseScanDestination(formatScanDestination(key))).toEqual(key)
  })

  it('writes the documented keys', () => {
    expect(formatScanDestination({ kind: 'binder', binderId: 4, gapsOnly: true })).toBe(
      'binder:4:gaps',
    )
    expect(formatScanDestination({ kind: 'deck', deckId: 9 })).toBe('deck:9')
  })
})

describe('sameScanTarget', () => {
  it('treats a binder with and without gaps-only as the same place', () => {
    expect(
      sameScanTarget(
        { kind: 'binder', binderId: 1, gapsOnly: false },
        { kind: 'binder', binderId: 1, gapsOnly: true },
      ),
    ).toBe(true)
  })

  it('tells different binders, decks and surfaces apart', () => {
    expect(
      sameScanTarget(
        { kind: 'binder', binderId: 1, gapsOnly: false },
        { kind: 'binder', binderId: 2, gapsOnly: false },
      ),
    ).toBe(false)
    expect(sameScanTarget({ kind: 'deck', deckId: 1 }, { kind: 'deck', deckId: 2 })).toBe(false)
    expect(sameScanTarget({ kind: 'collection' }, { kind: 'wishlist' })).toBe(false)
    expect(sameScanTarget({ kind: 'wishlist' }, { kind: 'wishlist' })).toBe(true)
  })
})

describe('scanRoute', () => {
  it('links every place by its explicit key — the collection too', () => {
    // A bare /scan resumes the remembered destination, so a link that names the collection
    // must say so, or "Scan into your collection" would land in, say, a deck.
    expect(scanRoute({ kind: 'collection' })).toEqual({
      path: '/scan',
      query: { to: 'collection' },
    })
    expect(parseScanDestination(scanRoute({ kind: 'collection' }).query.to)).toEqual({
      kind: 'collection',
    })
    expect(scanRoute({ kind: 'wishlist' })).toEqual({ path: '/scan', query: { to: 'wishlist' } })
    expect(scanRoute({ kind: 'binder', binderId: 4, gapsOnly: true })).toEqual({
      path: '/scan',
      query: { to: 'binder:4:gaps' },
    })
    const key: ScanDestinationKey = { kind: 'binder', binderId: 4, gapsOnly: false }
    expect(parseScanDestination(scanRoute(key).query.to)).toEqual(key)
  })
})
