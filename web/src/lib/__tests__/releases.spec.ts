import { describe, expect, it } from 'vitest'
import type { CardSet, ReleaseCalendar, SecretLairDropRelease, SetRelease } from '@/lib/api'
import {
  RELEASE_HEADS_UP_ANCHOR,
  RELEASE_HEADS_UP_PATH,
  WINDOW_MONTHS,
  addMonths,
  calendarBounds,
  calendarMonths,
  calendarWindow,
  clampMonth,
  defaultTopMonth,
  entryKindLabel,
  entryName,
  entryPath,
  isUpcoming,
  isSecretLairEntry,
  isoDate,
  jumpToYear,
  monthAnchorId,
  monthCountLabel,
  monthKeysBetween,
  monthQuery,
  navigableMonths,
  navigableYears,
  parseMonthParam,
  releaseGroups,
  releasesPath,
  resolveTopMonth,
  windowSteps,
  setTypeLabel,
} from '@/lib/releases'

function set(code: string, released_at: string, extra: Partial<SetRelease> = {}): SetRelease {
  return {
    set: { code, name: code.toUpperCase(), released_at } as CardSet,
    released_at,
    secret_lair: false,
    precons: [],
    products: [],
    ...extra,
  }
}

function drop(slug: string, released_at: string): SecretLairDropRelease {
  return { slug, title: `Drop ${slug}`, set_code: 'sld', released_at, products: [] }
}

function calendar(
  from: string,
  to: string,
  sets: SetRelease[],
  secret_lair_drops: SecretLairDropRelease[] = [],
): ReleaseCalendar {
  return { from, to, sets, secret_lair_drops }
}

describe('calendarWindow', () => {
  it('is month-aligned: the first of last month through the end of five months ahead', () => {
    expect(calendarWindow(new Date(2026, 8, 8))).toEqual({ from: '2026-08-01', to: '2027-02-28' })
    // The same window for every day of the month — that is what keeps the URL stable.
    expect(calendarWindow(new Date(2026, 8, 30))).toEqual(calendarWindow(new Date(2026, 8, 1)))
  })

  it('rolls across a year boundary and lands on real month ends', () => {
    expect(calendarWindow(new Date(2026, 0, 15))).toEqual({ from: '2025-12-01', to: '2026-06-30' })
    // A leap February as the last month.
    expect(calendarWindow(new Date(2027, 8, 1)).to).toBe('2028-02-29')
  })

  it('stays inside the API cap of 366 days', () => {
    for (const month of [0, 3, 6, 11]) {
      const { from, to } = calendarWindow(new Date(2026, month, 1))
      const days = (Date.parse(to) - Date.parse(from)) / 86_400_000 + 1
      expect(days).toBeLessThanOrEqual(366)
    }
  })

  it('is unchanged when anchored on the default top month', () => {
    const today = new Date(2026, 8, 8)
    expect(defaultTopMonth(today)).toBe('2027-02')
    expect(calendarWindow(today, defaultTopMonth(today))).toEqual(calendarWindow(today))
  })

  it('anchors on a given top month: the seven months ending with it', () => {
    const today = new Date(2026, 8, 8)
    expect(WINDOW_MONTHS).toBe(7)
    expect(calendarWindow(today, '2010-09')).toEqual({ from: '2010-03-01', to: '2010-09-30' })
    // Across a year boundary, with a leap February at the end.
    expect(calendarWindow(today, '2024-02')).toEqual({ from: '2023-08-01', to: '2024-02-29' })
    expect(calendarWindow(today, '1993-12')).toEqual({ from: '1993-06-01', to: '1993-12-31' })
  })
})

describe('month keys', () => {
  it('adds and subtracts months across year boundaries', () => {
    expect(addMonths('2026-09', 5)).toBe('2027-02')
    expect(addMonths('2026-01', -1)).toBe('2025-12')
    expect(addMonths('2026-03', -WINDOW_MONTHS)).toBe('2025-08')
    expect(addMonths('2026-03', 0)).toBe('2026-03')
  })

  it('parses a ?month= value, ignoring anything that is not a real YYYY-MM', () => {
    expect(parseMonthParam('2019-04')).toBe('2019-04')
    for (const bad of [undefined, null, '', '2019-4', '2019-13', '2019-00', '19-04', 'abc']) {
      expect(parseMonthParam(bad)).toBeNull()
    }
    // A repeated param arrives as an array — ignored rather than guessed at.
    expect(parseMonthParam(['2019-04', '2020-01'])).toBeNull()
    // Years 0–99 would be read as 1900–1999 by `Date` — refused like any malformed value.
    for (const early of ['0050-03', '0000-01', '0999-12']) expect(parseMonthParam(early)).toBeNull()
    expect(parseMonthParam('1000-01')).toBe('1000-01')
  })

  it('names the section anchor from the month key', () => {
    expect(monthAnchorId('2026-09')).toBe('releases-2026-09')
  })
})

describe('navigation bounds', () => {
  const today = new Date(2026, 8, 8)
  const sets = [
    { released_at: '1993-08-05' },
    { released_at: null },
    { released_at: '2026-09-25' },
    { released_at: 'not-a-date' },
  ]

  it('runs from the first dated set to the default top (or a later set)', () => {
    expect(calendarBounds(sets, today)).toEqual({ earliest: '1993-08', latest: '2027-02' })
    expect(calendarBounds([...sets, { released_at: '2027-11-14' }], today)).toEqual({
      earliest: '1993-08',
      latest: '2027-11',
    })
  })

  it('knows neither bound while the set list loads (or if it failed)', () => {
    expect(calendarBounds(undefined, today)).toEqual({ earliest: null, latest: null })
    // A loaded list with no dated set still has the default top as its latest bound.
    expect(calendarBounds([], today)).toEqual({ earliest: null, latest: '2027-02' })
  })

  it('clamps a month into the bounds', () => {
    const bounds = calendarBounds(sets, today)
    expect(clampMonth('1980-01', bounds)).toBe('1993-08')
    expect(clampMonth('2030-01', bounds)).toBe('2027-02')
    expect(clampMonth('2010-05', bounds)).toBe('2010-05')
    expect(clampMonth('1980-01', { earliest: null, latest: '2027-02' })).toBe('1980-01')
  })

  it('resolves the top month from the param: default when absent or bad, clamped otherwise', () => {
    const bounds = calendarBounds(sets, today)
    expect(resolveTopMonth(undefined, today, bounds)).toBe('2027-02')
    expect(resolveTopMonth('garbage', today, bounds)).toBe('2027-02')
    expect(resolveTopMonth('2010-05', today, bounds)).toBe('2010-05')
    expect(resolveTopMonth('1901-01', today, bounds)).toBe('1993-08')
    expect(resolveTopMonth('2099-12', today, bounds)).toBe('2027-02')
  })

  it('uses a parsed param as-is while the bounds are unknown, on either side', () => {
    const unknown = calendarBounds(undefined, today)
    expect(resolveTopMonth('2099-12', today, unknown)).toBe('2099-12')
    expect(resolveTopMonth('1901-01', today, unknown)).toBe('1901-01')
    expect(resolveTopMonth(undefined, today, unknown)).toBe('2027-02')
    expect(resolveTopMonth('0050-03', today, unknown)).toBe('2027-02')
  })
})

describe('window stepping and jumping', () => {
  const today = new Date(2026, 8, 8)
  const bounds = { earliest: '1993-08', latest: '2027-02' }

  it('steps a whole window each way, closed at the bounds', () => {
    expect(windowSteps('2027-02', bounds)).toEqual({ older: '2026-07', newer: null })
    expect(windowSteps('2026-07', bounds)).toEqual({ older: '2025-12', newer: '2027-02' })
    // A step that would pass the latest bound lands on it.
    expect(windowSteps('2026-10', bounds).newer).toBe('2027-02')
  })

  it('closes Older once the window reaches the first set, and not before', () => {
    // 1994-03's window is 1993-09…1994-03: one more month (1993-08) is still older.
    expect(windowSteps('1994-03', bounds).older).toBe('1993-08')
    // 1994-02's window reaches 1993-08 itself.
    expect(windowSteps('1994-02', bounds).older).toBeNull()
    expect(windowSteps('1993-08', bounds).older).toBeNull()
    // No lower bound known yet: Older stays open.
    expect(windowSteps('1993-08', { earliest: null, latest: '2027-02' }).older).toBe('1993-01')
    // Neither bound known: both ways stay open.
    expect(windowSteps('2027-02', { earliest: null, latest: null })).toEqual({
      older: '2026-07',
      newer: '2027-09',
    })
  })

  it('reaches the first set by stepping back from the default window', () => {
    let top = defaultTopMonth(today)
    let steps = 0
    for (;;) {
      const older = windowSteps(top, bounds).older
      if (!older) break
      top = older
      steps++
    }
    expect(addMonths(top, -(WINDOW_MONTHS - 1)) <= bounds.earliest).toBe(true)
    expect(top >= bounds.earliest).toBe(true)
    expect(steps).toBeGreaterThan(40)
  })

  it('drops the param for the default window so the plain path stays canonical', () => {
    expect(monthQuery('2027-02', today)).toEqual({})
    expect(monthQuery('2010-05', today)).toEqual({ month: '2010-05' })
  })

  it('offers the years and months between the bounds, newest first', () => {
    const years = navigableYears(bounds)
    expect(years[0]).toBe(2027)
    expect(years[years.length - 1]).toBe(1993)
    expect(years).toHaveLength(35)
    expect(navigableYears({ earliest: null, latest: '2027-02' })).toEqual([])
    expect(navigableYears({ earliest: null, latest: null })).toEqual([])
    expect(navigableMonths(2027, bounds)).toEqual(['2027-02', '2027-01'])
    expect(navigableMonths(1993, bounds)).toEqual([
      '1993-12',
      '1993-11',
      '1993-10',
      '1993-09',
      '1993-08',
    ])
    expect(navigableMonths(2010, bounds)).toHaveLength(12)
  })

  it('keeps the month when jumping years, pulled into the bounds', () => {
    expect(jumpToYear(2010, '2026-09', bounds)).toBe('2010-09')
    expect(jumpToYear(1993, '2026-03', bounds)).toBe('1993-08')
    expect(jumpToYear(2027, '2010-09', bounds)).toBe('2027-02')
  })
})

describe('isoDate', () => {
  it('formats a local calendar day without a timezone shift', () => {
    expect(isoDate(new Date(2026, 0, 5))).toBe('2026-01-05')
    expect(isoDate(new Date(2026, 11, 31, 23, 59))).toBe('2026-12-31')
  })
})

describe('monthKeysBetween', () => {
  it('lists every month of the window inclusive', () => {
    expect(monthKeysBetween('2026-11-15', '2027-02-03')).toEqual([
      '2026-11',
      '2026-12',
      '2027-01',
      '2027-02',
    ])
    expect(monthKeysBetween('2026-05-01', '2026-05-31')).toEqual(['2026-05'])
  })

  it('answers nothing for a reversed or unparseable window', () => {
    expect(monthKeysBetween('2026-06-01', '2026-05-01')).toEqual([])
    expect(monthKeysBetween('soon', '2026-05-01')).toEqual([])
  })
})

describe('calendarMonths', () => {
  const today = new Date(2026, 8, 8)

  it('folds sets and drops into every month of the window, newest month first', () => {
    const months = calendarMonths(
      calendar(
        '2026-08-01',
        '2026-10-31',
        [set('oct', '2026-10-09'), set('aug', '2026-08-01')],
        [drop('sept-drop', '2026-09-25')],
      ),
      today,
    )
    expect(months.map((m) => m.key)).toEqual(['2026-10', '2026-09', '2026-08'])
    expect(months.map((m) => m.entries.map((e) => e.key))).toEqual([
      ['set:oct'],
      ['drop:sept-drop'],
      ['set:aug'],
    ])
    expect(months.map((m) => m.current)).toEqual([false, true, false])
    // The label is the viewer's locale; pin the pieces rather than one locale's spelling.
    expect(months[1]?.label).toMatch(/2026/)
  })

  it('keeps an empty month as a section rather than dropping it', () => {
    const months = calendarMonths(calendar('2026-08-01', '2026-09-30', []), today)
    expect(months.map((m) => [m.key, m.entries.length, m.groups.length])).toEqual([
      ['2026-09', 0, 0],
      ['2026-08', 0, 0],
    ])
    expect(monthCountLabel(months[0]!)).toBe('')
  })

  it('leaves out the months before the first set, but never one holding an entry', () => {
    const months = calendarMonths(
      calendar('1993-02-01', '1993-08-31', [set('lea', '1993-08-05'), set('odd', '1993-03-01')]),
      today,
      '1993-08',
    )
    expect(months.map((m) => m.key)).toEqual(['1993-08', '1993-03'])
  })

  it('splits a month into Sets then Secret Lair, each latest first', () => {
    const months = calendarMonths(
      calendar(
        '2026-09-01',
        '2026-09-30',
        [
          set('blb', '2026-09-02'),
          set('slz', '2026-09-20', { secret_lair: true }),
          set('dsk', '2026-09-27'),
        ],
        [drop('late', '2026-09-28'), drop('early', '2026-09-03')],
      ),
      today,
    )
    const month = months[0]!
    expect(month.groups.map((g) => [g.kind, g.label, g.entries.map((e) => e.key)])).toEqual([
      ['sets', 'Sets', ['set:dsk', 'set:blb']],
      ['secret-lair', 'Secret Lair', ['drop:late', 'set:slz', 'drop:early']],
    ])
    // Nothing is lost or doubled by the split.
    expect(month.groups.flatMap((g) => g.entries)).toHaveLength(month.entries.length)
    expect(monthCountLabel(month)).toBe('2 sets · 3 Secret Lair')
  })

  it('omits an empty group and words a single set', () => {
    const [onlySets] = calendarMonths(
      calendar('2026-09-01', '2026-09-30', [set('blb', '2026-09-02')]),
      today,
    )
    expect(onlySets!.groups.map((g) => g.kind)).toEqual(['sets'])
    expect(monthCountLabel(onlySets!)).toBe('1 set')

    const [onlyDrops] = calendarMonths(
      calendar('2026-09-01', '2026-09-30', [], [drop('a', '2026-09-02')]),
      today,
    )
    expect(onlyDrops!.groups.map((g) => g.kind)).toEqual(['secret-lair'])
    expect(monthCountLabel(onlyDrops!)).toBe('1 Secret Lair')
  })

  it('classifies off the API fields alone — never the name or code', () => {
    const [month] = calendarMonths(
      calendar(
        '2026-09-01',
        '2026-09-30',
        // An `sl`-looking code the API did NOT flag stays a set; a flagged one is Secret Lair.
        [set('slx', '2026-09-02'), set('abc', '2026-09-03', { secret_lair: true })],
        [drop('d', '2026-09-04')],
      ),
      today,
    )
    expect(month!.entries.map((e) => [e.key, isSecretLairEntry(e)])).toEqual([
      ['drop:d', true],
      ['set:abc', true],
      ['set:slx', false],
    ])
    expect(releaseGroups([]).length).toBe(0)
  })

  it('lists entries latest first within a month, a shared day still set → drop → name', () => {
    const months = calendarMonths(
      calendar(
        '2026-09-01',
        '2026-09-30',
        [set('early', '2026-09-02'), set('zzz', '2026-09-25'), set('aaa', '2026-09-25')],
        [drop('mid', '2026-09-12'), drop('b', '2026-09-25'), drop('a', '2026-09-25')],
      ),
      today,
    )
    expect(months[0]?.entries.map((e) => e.key)).toEqual([
      'set:aaa',
      'set:zzz',
      'drop:a',
      'drop:b',
      'drop:mid',
      'set:early',
    ])
  })

  it('orders a shared day set first, then drops, then by name', () => {
    const months = calendarMonths(
      calendar(
        '2026-09-01',
        '2026-09-30',
        [set('zzz', '2026-09-25'), set('aaa', '2026-09-25')],
        [drop('b', '2026-09-25'), drop('a', '2026-09-25')],
      ),
      today,
    )
    expect(months[0]?.entries.map((e) => e.key)).toEqual(['set:aaa', 'set:zzz', 'drop:a', 'drop:b'])
  })

  it('gives an entry outside the window months a home instead of losing it', () => {
    const months = calendarMonths(
      calendar('2026-09-01', '2026-09-30', [set('late', '2026-11-01')]),
      today,
    )
    expect(months.map((m) => m.key)).toEqual(['2026-11', '2026-09'])
  })
})

describe('entry helpers', () => {
  const today = new Date(2026, 8, 8)
  const setEntry = calendarMonths(
    calendar('2026-09-01', '2026-09-30', [set('blb', '2026-09-08')]),
    today,
  )[0]!.entries[0]!
  const zeta = calendarMonths(
    calendar('2026-09-01', '2026-09-30', [set('slz', '2026-09-02', { secret_lair: true })]),
    today,
  )[0]!.entries[0]!
  const dropEntry = calendarMonths(
    calendar('2026-09-01', '2026-09-30', [], [drop('wild-in-bloom', '2026-09-25')]),
    today,
  )[0]!.entries[0]!

  it('names and links each kind to the page it already has', () => {
    expect(entryName(setEntry)).toBe('BLB')
    expect(entryPath('mtg', setEntry)).toBe('/cards/mtg/sets/blb')
    expect(entryName(dropEntry)).toBe('Drop wild-in-bloom')
    // The Secret Lair set page, filtered to the drop by its title — the by-drop view's own
    // `?drop=` filter — since a drop has no page of its own.
    expect(entryPath('mtg', dropEntry)).toBe('/cards/mtg/sets/sld?drop=Drop+wild-in-bloom')
  })

  it('labels the kind the way the heads-up opt-ins word it', () => {
    expect(entryKindLabel(setEntry)).toBe('Set')
    expect(entryKindLabel(zeta)).toBe('Secret Lair set')
    expect(entryKindLabel(dropEntry)).toBe('Secret Lair drop')
  })

  it('reads release day itself as released, tomorrow as upcoming', () => {
    expect(isUpcoming(setEntry, today)).toBe(false)
    expect(isUpcoming(dropEntry, today)).toBe(true)
  })
})

describe('setTypeLabel', () => {
  it('names the admitted set types and humanises the rest', () => {
    expect(setTypeLabel('expansion')).toBe('Expansion')
    expect(setTypeLabel('draft_innovation')).toBe('Draft innovation')
    expect(setTypeLabel('box')).toBe('Box set')
    expect(setTypeLabel('starter')).toBe('Starter')
    expect(setTypeLabel('duel_deck')).toBe('Duel deck')
    expect(setTypeLabel(null)).toBeNull()
    expect(setTypeLabel('')).toBeNull()
  })
})

describe('paths', () => {
  it('builds the per-game path and the heads-up deep link from one spelling', () => {
    expect(releasesPath('mtg')).toBe('/releases/mtg')
    expect(releasesPath('a b')).toBe('/releases/a%20b')
    expect(RELEASE_HEADS_UP_PATH).toBe(`/alerts#${RELEASE_HEADS_UP_ANCHOR}`)
  })
})
