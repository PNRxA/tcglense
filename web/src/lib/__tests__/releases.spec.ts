import { describe, expect, it } from 'vitest'
import type { CardSet, ReleaseCalendar, SecretLairDropRelease, SetRelease } from '@/lib/api'
import {
  OTHER_TYPE,
  RELEASE_HEADS_UP_ANCHOR,
  RELEASE_HEADS_UP_PATH,
  RELEASE_TYPE_ORDER,
  SALE_TIME_UNKNOWN_NOTE,
  SECRET_LAIR_TYPE,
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
  entryTypeKey,
  filterCalendarMonths,
  isUpcoming,
  isSecretLairEntry,
  isoDate,
  jumpToYear,
  monthAnchorId,
  monthCountLabel,
  monthItems,
  monthKeysBetween,
  monthQuery,
  navigableMonths,
  navigableYears,
  parseMonthParam,
  parseTypeParam,
  releaseCountLabel,
  releaseGroups,
  releaseTypeLabel,
  releaseTypeOptions,
  releasesPath,
  resolveTopMonth,
  saleTimeUnknownNote,
  selectedReleaseTypes,
  serialiseTypeParam,
  windowSteps,
  setTypeLabel,
  visibleCalendarMonths,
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

function drop(
  slug: string,
  released_at: string,
  sale: SecretLairDropRelease['sale'] = null,
  sale_time_unknown = false,
): SecretLairDropRelease {
  return {
    slug,
    title: `Drop ${slug}`,
    set_code: 'sld',
    released_at,
    products: [],
    sale,
    sale_time_unknown,
  }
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

  it('keeps a scheduled drop upcoming until its sale starts, not until local midnight', () => {
    const scheduled = calendarMonths(
      calendar(
        '2026-09-01',
        '2026-09-30',
        [],
        [
          drop('monday', '2026-09-28', {
            queue_opens_at: '2026-09-28T15:00:00Z',
            starts_at: '2026-09-28T16:00:00Z',
          }),
        ],
      ),
      today,
    )[0]!.entries[0]!
    // Sale day, but before the start instant: still upcoming.
    expect(isUpcoming(scheduled, new Date('2026-09-28T15:59:59Z'))).toBe(true)
    expect(isUpcoming(scheduled, new Date('2026-09-28T16:00:00Z'))).toBe(false)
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

describe('release-type filter', () => {
  const today = new Date(2026, 8, 8)
  const typed = (code: string, released_at: string, set_type: string | null) =>
    set(code, released_at, {
      set: { code, name: code.toUpperCase(), released_at, set_type } as CardSet,
    })

  // September: two expansions, a commander set, the API's own Secret Lair set (a `box`) and a
  // drop; August: one expansion; July: nothing at all.
  const months = calendarMonths(
    calendar(
      '2026-07-01',
      '2026-09-30',
      [
        typed('blb', '2026-09-02', 'expansion'),
        typed('dsk', '2026-09-20', 'expansion'),
        typed('blc', '2026-09-10', 'commander'),
        { ...typed('slz', '2026-09-12', 'box'), secret_lair: true },
        typed('mh3', '2026-08-02', 'expansion'),
      ],
      [drop('wild', '2026-09-25')],
    ),
    today,
  )
  const entries = months.flatMap((m) => m.entries)
  const byKey = (key: string) => entries.find((e) => e.key === key)!

  it('keys an entry off the API fields: drops and flagged sets are Secret Lair', () => {
    expect(entryTypeKey(byKey('drop:wild'))).toBe(SECRET_LAIR_TYPE)
    expect(entryTypeKey(byKey('set:slz'))).toBe(SECRET_LAIR_TYPE)
    expect(entryTypeKey(byKey('set:blb'))).toBe('expansion')
    expect(entryTypeKey(byKey('set:blc'))).toBe('commander')
    // Every admitted set type is its own slug; a set without one is "other".
    for (const slug of RELEASE_TYPE_ORDER.filter((k) => k !== SECRET_LAIR_TYPE)) {
      const [m] = calendarMonths(
        calendar('2026-09-01', '2026-09-30', [typed('x', '2026-09-02', slug)]),
        today,
      )
      expect(entryTypeKey(m!.entries[0]!)).toBe(slug)
    }
    const [bare] = calendarMonths(
      calendar('2026-09-01', '2026-09-30', [typed('x', '2026-09-02', null)]),
      today,
    )
    expect(entryTypeKey(bare!.entries[0]!)).toBe(OTHER_TYPE)
    // An `sl`-looking code the API didn't flag is still just its set type.
    const [slx] = calendarMonths(
      calendar('2026-09-01', '2026-09-30', [typed('slx', '2026-09-02', 'box')]),
      today,
    )
    expect(entryTypeKey(slx!.entries[0]!)).toBe('box')
  })

  it('labels the types, Secret Lair included', () => {
    expect(releaseTypeLabel(SECRET_LAIR_TYPE)).toBe('Secret Lair')
    expect(releaseTypeLabel('expansion')).toBe('Expansion')
    expect(releaseTypeLabel('funny')).toBe('Un-set')
    expect(releaseTypeLabel('duel_deck')).toBe('Duel deck')
    expect(releaseTypeLabel(OTHER_TYPE)).toBe('Other')
  })

  it('offers the whole known vocabulary in order, counted, Secret Lair last', () => {
    const options = releaseTypeOptions(entries)
    expect(options.map((o) => o.key)).toEqual(RELEASE_TYPE_ORDER)
    expect(Object.fromEntries(options.map((o) => [o.key, o.count]))).toEqual({
      core: 0,
      expansion: 3,
      commander: 1,
      draft_innovation: 0,
      masters: 0,
      funny: 0,
      box: 0,
      secret_lair: 2,
    })
    // Stable while paging: an empty window offers the same row.
    expect(releaseTypeOptions([]).map((o) => o.key)).toEqual(RELEASE_TYPE_ORDER)
  })

  it('adds an unexpected slug the window holds, before Secret Lair', () => {
    const [m] = calendarMonths(
      calendar('2026-09-01', '2026-09-30', [
        typed('x', '2026-09-02', 'starter'),
        typed('y', '2026-09-03', null),
      ]),
      today,
    )
    const options = releaseTypeOptions(m!.entries)
    expect(options.slice(-3).map((o) => [o.key, o.label, o.count])).toEqual([
      ['other', 'Other', 1],
      ['starter', 'Starter', 1],
      ['secret_lair', 'Secret Lair', 0],
    ])
  })

  it('parses the param leniently and never throws', () => {
    expect(parseTypeParam('expansion,secret_lair')).toEqual(['expansion', 'secret_lair'])
    expect(parseTypeParam(' Expansion , ,expansion,x-y,<b>,9a ')).toEqual(['expansion'])
    expect(parseTypeParam(['core', 'masters,core'])).toEqual(['core', 'masters'])
    expect(parseTypeParam(undefined)).toEqual([])
    expect(parseTypeParam(null)).toEqual([])
    expect(parseTypeParam('')).toEqual([])
    expect(parseTypeParam(42)).toEqual([])
  })

  it('selects only what the options offer, and round-trips through the param', () => {
    const options = releaseTypeOptions(entries)
    expect(selectedReleaseTypes('secret_lair,bogus,expansion', options)).toEqual([
      'expansion',
      'secret_lair',
    ])
    expect(selectedReleaseTypes('bogus', options)).toEqual([])
    expect(serialiseTypeParam(['secret_lair', 'expansion', 'expansion'], options)).toBe(
      'expansion,secret_lair',
    )
    expect(serialiseTypeParam([], options)).toBeUndefined()
    expect(serialiseTypeParam(['bogus'], options)).toBeUndefined()
    const value = serialiseTypeParam(['commander', 'core'], options)
    expect(selectedReleaseTypes(value, options)).toEqual(['core', 'commander'])
  })

  it('leaves the months alone with nothing selected', () => {
    const same = filterCalendarMonths(months, [])
    expect(same).toEqual(months)
    expect(same.every((m) => m.hidden === 0)).toBe(true)
  })

  it('filters entries and groups, keeps every month, and counts what it hid', () => {
    const filtered = filterCalendarMonths(months, [SECRET_LAIR_TYPE])
    expect(filtered.map((m) => [m.key, m.entries.map((e) => e.key), m.hidden])).toEqual([
      ['2026-09', ['drop:wild', 'set:slz'], 3],
      ['2026-08', [], 1],
      ['2026-07', [], 0],
    ])
    expect(filtered[0]!.groups.map((g) => g.kind)).toEqual(['secret-lair'])
    expect(monthCountLabel(filtered[0]!)).toBe('2 Secret Lair')
    // August had releases, none matching; July had nothing at all — the view words them apart.
    expect(filtered[1]!.entries.length === 0 && filtered[1]!.hidden > 0).toBe(true)
    expect(filtered[2]!.entries.length === 0 && filtered[2]!.hidden === 0).toBe(true)

    const sets = filterCalendarMonths(months, ['expansion', 'commander'])
    expect(sets[0]!.groups.map((g) => [g.kind, g.entries.map((e) => e.key)])).toEqual([
      ['sets', ['set:dsk', 'set:blc', 'set:blb']],
    ])
    expect(monthCountLabel(sets[0]!)).toBe('3 sets')
    expect(sets[1]!.entries.map((e) => e.key)).toEqual(['set:mh3'])
  })

  it('hides the months with nothing to show only when asked, after the filter', () => {
    expect(visibleCalendarMonths(months, false)).toEqual(months)
    expect(visibleCalendarMonths(months, true).map((m) => m.key)).toEqual(
      months.filter((m) => m.entries.length).map((m) => m.key),
    )
    // A month the filter emptied goes the same as one with nothing in it at all.
    const filtered = filterCalendarMonths(months, [SECRET_LAIR_TYPE])
    expect(visibleCalendarMonths(filtered, true).map((m) => m.key)).toEqual(['2026-09'])
    expect(visibleCalendarMonths(filtered, false)).toHaveLength(3)
    // A new array either way — the caller's list is never handed back to be mutated.
    expect(visibleCalendarMonths(months, false)).not.toBe(months)
  })

  it('words the header count, saying when it is filtered', () => {
    expect(releaseCountLabel(16, 16, false)).toBe('16 releases')
    expect(releaseCountLabel(1, 1, false)).toBe('1 release')
    expect(releaseCountLabel(3, 16, true)).toBe('3 of 16 releases match the type filter')
    expect(releaseCountLabel(1, 16, true)).toBe('1 of 16 releases matches the type filter')
    expect(releaseCountLabel(0, 1, true)).toBe('0 of 1 release match the type filter')
  })
})

describe('monthItems', () => {
  // A PST Monday superdrop (two drops, one sale), a set the same day, an unscheduled Friday
  // convention drop, and a single-drop sale the Monday after.
  const sale7 = { queue_opens_at: '2026-12-07T16:00:00Z', starts_at: '2026-12-07T17:00:00Z' }
  const sale14 = { queue_opens_at: '2026-12-14T16:00:00Z', starts_at: '2026-12-14T17:00:00Z' }
  const entries = calendarMonths(
    calendar(
      '2026-12-01',
      '2026-12-31',
      [set('xyz', '2026-12-07')],
      [
        drop('b-super', '2026-12-07', sale7),
        drop('a-super', '2026-12-07', sale7),
        drop('con', '2026-12-11'),
        drop('next', '2026-12-14', sale14),
      ],
    ),
    new Date(2026, 11, 1),
  )[0]!.entries
  const shape = (now: string) =>
    monthItems(entries, Date.parse(now)).map((item) =>
      item.kind === 'sale'
        ? `sale(${item.sale.starts_at}): ${item.entries.map((e) => e.key).join(', ')}`
        : item.key,
    )

  it('puts one sale group before the drops sharing a pending sale instant', () => {
    // Latest first (the calendar's order); on the shared Monday the set leads, then the drops.
    expect(shape('2026-12-01T00:00:00Z')).toEqual([
      'sale(2026-12-14T17:00:00Z): drop:next',
      'drop:con',
      'set:xyz',
      'sale(2026-12-07T17:00:00Z): drop:a-super, drop:b-super',
    ])
    const superdrop = monthItems(entries, Date.parse('2026-12-01T00:00:00Z'))[3]!
    expect(superdrop.key).toBe('sale:drop:a-super')
  })

  it('dissolves a group once its sale has started, keeping the rows', () => {
    expect(shape('2026-12-07T17:00:00Z')).toEqual([
      'sale(2026-12-14T17:00:00Z): drop:next',
      'drop:con',
      'set:xyz',
      'drop:a-super',
      'drop:b-super',
    ])
  })

  it('groups the same runs inside the Secret Lair group, after a Secret Lair set that day', () => {
    // The month split and the type filter are order-preserving, so a superdrop stays one run:
    // a Secret Lair set on the sale Monday sorts ahead of the day's drops, never between them.
    const [month] = calendarMonths(
      calendar(
        '2026-12-01',
        '2026-12-31',
        [set('xyz', '2026-12-07'), set('slz', '2026-12-07', { secret_lair: true })],
        [
          drop('b-super', '2026-12-07', sale7),
          drop('a-super', '2026-12-07', sale7),
          drop('next', '2026-12-14', sale14),
        ],
      ),
      new Date(2026, 11, 1),
    )
    const lair = month!.groups.find((g) => g.kind === 'secret-lair')!
    const items = monthItems(lair.entries, Date.parse('2026-12-01T00:00:00Z'))
    expect(
      items.map((item) =>
        item.kind === 'sale' ? item.entries.map((e) => e.key).join(', ') : item.key,
      ),
    ).toEqual(['drop:next', 'set:slz', 'drop:a-super, drop:b-super'])
    // Counts stay per drop: the group counts 4 entries though it renders 3 items.
    expect(monthCountLabel(month!)).toBe('1 set · 4 Secret Lair')
    const filtered = filterCalendarMonths([month!], [SECRET_LAIR_TYPE])[0]!
    expect(monthItems(filtered.entries, Date.parse('2026-12-01T00:00:00Z'))).toHaveLength(3)
  })

  it('groups the drops of a confirmed off-Monday sale day under one countdown', () => {
    // The Wednesday Doomsdrop (issue #750): three drops dated 2026-12-16, each with a sale.
    const sale16 = { queue_opens_at: '2026-12-16T16:00:00Z', starts_at: '2026-12-16T17:00:00Z' }
    const wednesday = calendarMonths(
      calendar(
        '2026-12-01',
        '2026-12-31',
        [],
        [
          drop('bound-by-fate', '2026-12-16', sale16),
          drop('squirrel-girl', '2026-12-16', sale16),
          drop('will-of-doom', '2026-12-16', sale16),
        ],
      ),
      new Date(2026, 11, 15),
    )[0]!.entries
    const items = monthItems(wednesday, Date.parse('2026-12-15T12:00:00Z'))
    expect(items).toHaveLength(1)
    expect(items[0]!.kind).toBe('sale')
    expect(items[0]!.kind === 'sale' && items[0]!.entries).toHaveLength(3)
  })
})

describe('saleTimeUnknownNote', () => {
  const entryOf = (release: SecretLairDropRelease) =>
    calendarMonths(calendar('2026-12-01', '2026-12-31', [], [release]), new Date(2026, 11, 1))[0]!
      .entries[0]!
  // Local noon on Tue 2026-12-15, so the local calendar day is the 15th in every zone.
  const now = new Date(2026, 11, 15, 12).getTime()
  const sale = { queue_opens_at: '2026-12-21T16:00:00Z', starts_at: '2026-12-21T17:00:00Z' }

  it('says the sale time is unknown for an upcoming unscheduled drop, release day included', () => {
    expect(saleTimeUnknownNote(entryOf(drop('con', '2026-12-18', null, true)), now)).toBe(
      SALE_TIME_UNKNOWN_NOTE,
    )
    expect(saleTimeUnknownNote(entryOf(drop('today', '2026-12-15', null, true)), now)).toBe(
      SALE_TIME_UNKNOWN_NOTE,
    )
    // Never claims there is no sale or no queue.
    expect(SALE_TIME_UNKNOWN_NOTE).toMatch(/not known/)
    expect(SALE_TIME_UNKNOWN_NOTE).not.toMatch(/no (sale|queue)/i)
  })

  it('adds nothing to a past drop', () => {
    expect(saleTimeUnknownNote(entryOf(drop('old', '2026-12-04', null, true)), now)).toBeNull()
  })

  it('adds nothing to a drop with a sale, or to a straggler listing', () => {
    expect(saleTimeUnknownNote(entryOf(drop('monday', '2026-12-21', sale)), now)).toBeNull()
    // A straggler (a later date of a drop that already sold): no sale, but not unknown either.
    expect(saleTimeUnknownNote(entryOf(drop('late', '2026-12-28')), now)).toBeNull()
  })

  it('adds nothing to a set', () => {
    const setEntry = calendarMonths(
      calendar('2026-12-01', '2026-12-31', [set('xyz', '2026-12-18')]),
      new Date(2026, 11, 1),
    )[0]!.entries[0]!
    expect(saleTimeUnknownNote(setEntry, now)).toBeNull()
  })
})
