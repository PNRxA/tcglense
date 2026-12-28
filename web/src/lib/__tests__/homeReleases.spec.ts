import { describe, expect, it } from 'vitest'
import type { ReleaseCalendar } from '@/lib/api'
import { upcomingReleases } from '../homeReleases'

const today = new Date(2027, 0, 10)

function calendar(sets: [string, string][], drops: [string, string][]): ReleaseCalendar {
  return {
    from: '2026-12-01',
    to: '2027-06-30',
    sets: sets.map(([code, released_at]) => ({
      set: { code, name: `Set ${code}` },
      released_at,
      secret_lair: false,
      precons: [],
      products: [],
    })),
    secret_lair_drops: drops.map(([slug, released_at]) => ({
      slug,
      title: slug,
      set_code: 'sld',
      released_at,
      sale: null,
      products: [],
    })),
  } as unknown as ReleaseCalendar
}

describe('upcomingReleases', () => {
  it('lists only what is still ahead, soonest first', () => {
    const rows = upcomingReleases(
      calendar(
        [
          ['old', '2026-12-20'],
          ['now', '2027-01-10'],
          ['far', '2027-04-09'],
          ['near', '2027-02-05'],
          ['mid', '2027-03-01'],
        ],
        [],
      ),
      'mtg',
      today,
    )
    expect(rows.map((row) => row.name)).toEqual(['Set near', 'Set mid', 'Set far'])
    expect(rows[0]?.to).toBe('/cards/mtg/sets/near')
  })

  it('folds a day of Secret Lair drops into one row that opens the calendar', () => {
    const rows = upcomingReleases(
      calendar(
        [['far', '2027-04-09']],
        [
          ['A', '2027-02-01'],
          ['B', '2027-02-01'],
          ['Solo', '2027-03-01'],
        ],
      ),
      'mtg',
      today,
    )
    expect(rows.map((row) => [row.name, row.to])).toEqual([
      ['2 Secret Lair drops', '/releases/mtg'],
      ['Solo', '/cards/mtg/sets/sld?drop=Solo'],
      ['Set far', '/cards/mtg/sets/far'],
    ])
  })

  it('splits into the sets and the Secret Lair releases, naming every drop', () => {
    const both = calendar(
      [
        ['far', '2027-04-09'],
        ['slz', '2027-03-15'],
      ],
      [
        ['A', '2027-02-01'],
        ['B', '2027-02-01'],
      ],
    )
    both.sets[1]!.secret_lair = true
    const names = (kind: 'sets' | 'secret-lair') =>
      upcomingReleases(both, 'mtg', today, kind).map((row) => row.name)
    expect(names('sets')).toEqual(['Set far'])
    expect(names('secret-lair')).toEqual(['A', 'B', 'Set slz'])
  })
})
