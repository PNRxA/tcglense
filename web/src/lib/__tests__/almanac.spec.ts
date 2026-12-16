import { describe, expect, it } from 'vitest'
import type {
  AlmanacColorPie,
  AlmanacFunctionTags,
  AlmanacMethod,
  AlmanacTimeline,
  AlmanacYear,
} from '@/lib/api'
import {
  CHART_COLORS,
  biggestTagMove,
  functionTagHeadline,
  tagBucketGrid,
  tagShareSeries,
  tagTrendCaption,
  tagYearSpan,
  OTHER_COLOR,
  colorShareSeries,
  formatAverage,
  formatRecordValue,
  formatShare,
  humanise,
  keywordSeries,
  methodNotes,
  niceScale,
  peakYear,
  pieCellLabel,
  pieRows,
  recordCopy,
  recordValueParts,
  setTypeSeries,
  timelineCharts,
  trendEnds,
  trendSentence,
  unavailableRecordNote,
  valuesOver,
  yearSpan,
  yearTicks,
} from '@/lib/almanac'

const noColors = { white: 0, blue: 0, black: 0, red: 0, green: 0, multicolor: 0, colorless: 0 }

function year(y: number, overrides: Partial<AlmanacYear> = {}): AlmanacYear {
  return {
    year: y,
    printings: 10,
    new_printings: 8,
    reprint_printings: 2,
    new_cards: 8,
    lands: 1,
    avg_mana_value: 3,
    colors: { ...noColors, white: 3, blue: 1 },
    creatures_averaged: 4,
    avg_power: 2,
    avg_toughness: 3,
    avg_rules_text_chars: 50,
    avg_keywords: 0.5,
    top_keywords: [],
    sets_released: 1,
    sets_by_type: [{ set_type: 'expansion', sets: 1 }],
    ...overrides,
  }
}

const method: AlmanacMethod = {
  as_of: '2026-12-16',
  excluded_layouts: ['token', 'art_series'],
  excluded_set_types: ['memorabilia'],
  design_excluded_set_types: ['funny'],
  excluded: {
    folded_variants: 1,
    digital: 2,
    non_english: 3,
    layout: 4,
    set_type: 5,
    undated: 6,
    future: 7,
  },
  printings: 12345,
  cards: 678,
}

describe('wording', () => {
  it('humanises a server key', () => {
    expect(humanise('draft_innovation')).toBe('Draft innovation')
    expect(humanise('mana-rock')).toBe('Mana rock')
  })

  it('formats shares and averages, never printing a gap as zero', () => {
    expect(formatShare(0.257)).toBe('26%')
    expect(formatShare(0.001)).toBe('<1%')
    expect(formatShare(0)).toBe('0%')
    expect(formatShare(null)).toBe('—')
    expect(formatAverage(null)).toBe('—')
    expect(formatAverage(3.456)).toBe('3.46')
  })
})

describe('the year axis', () => {
  it('spans every year from first to last, a missing year a gap', () => {
    const years = [year(2019), year(2021)]
    expect(yearSpan(years)).toEqual([2019, 2020, 2021])
    expect(yearSpan([])).toEqual([])
    expect(valuesOver([2019, 2020, 2021], years, (y) => y.new_cards)).toEqual([8, null, 8])
  })

  it('thins the labels on a long span onto round years', () => {
    const span = Array.from({ length: 34 }, (_, i) => 1993 + i)
    expect(yearTicks([2024, 2025, 2026], 10)).toEqual([2024, 2025, 2026])
    expect(yearTicks(span, 8)).toEqual([1995, 2000, 2005, 2010, 2015, 2020, 2025])
    expect(yearTicks(span, 20)).toHaveLength(17)
  })

  it('rounds the axis top and its ticks', () => {
    expect(niceScale(95)).toEqual({ max: 100, ticks: [0, 25, 50, 75, 100] })
    expect(niceScale(2).max).toBe(2)
    expect(niceScale(0)).toEqual({ max: 1, ticks: [0, 1] })
  })
})

describe('series', () => {
  it('caps the set types and folds the rest into a neutral Other', () => {
    const years = [
      year(2020, {
        sets_by_type: ['a', 'b', 'c', 'd', 'e', 'f'].map((t, i) => ({ set_type: t, sets: 10 - i })),
      }),
    ]
    const series = setTypeSeries([2020], years)
    expect(series.map((s) => s.key)).toEqual(['a', 'b', 'c', 'd', 'other'])
    expect(series[4]).toMatchObject({ color: OTHER_COLOR, values: [11] })
    expect(series[0]!.color).toBe(CHART_COLORS[0])
    // One type over the cap is named rather than folded alone.
    const five = setTypeSeries(
      [2020],
      [
        year(2020, {
          sets_by_type: ['a', 'b', 'c', 'd', 'e'].map((t) => ({ set_type: t, sets: 1 })),
        }),
      ],
    )
    expect(five.map((s) => s.key)).toEqual(['a', 'b', 'c', 'd', 'e'])
  })

  it('normalises colour shares per year, a year with no non-land cards a gap', () => {
    const series = colorShareSeries([2020, 2021], [year(2020), year(2021, { colors: noColors })])
    const white = series.find((s) => s.key === 'white')!
    expect(white.values).toEqual([0.75, null])
    expect(white.outlined).toBe(true)
    expect(series.map((s) => s.label)).toContain('Multicolour')
  })

  it('keeps each keyword on the colour of its place in the list', () => {
    const trends = ['Flying', 'Trample', 'Haste', 'Ward', 'Reach', 'Menace'].map((keyword) => ({
      keyword,
      cards: 1,
      by_year: [{ year: 2020, cards: 1 }],
    }))
    const series = keywordSeries([2019, 2020], trends)
    expect(series).toHaveLength(5)
    expect(series[1]).toMatchObject({ key: 'Trample', color: CHART_COLORS[1], values: [null, 1] })
  })
})

describe('takeaways', () => {
  const years = [
    year(2020, { new_cards: 5, avg_mana_value: 2 }),
    year(2021, { new_cards: 9, avg_mana_value: null }),
    year(2022, { new_cards: 7, avg_mana_value: 3 }),
    year(2023, { new_cards: 50, avg_mana_value: 1 }),
  ]

  it('never names the partial year as the peak', () => {
    expect(peakYear(years, (y) => y.new_cards, 2023)).toEqual({ year: 2021, value: 9 })
    expect(peakYear(years, () => 0, null)).toBeNull()
  })

  it('compares the first and last complete years with a value', () => {
    const ends = trendEnds(years, (y) => y.avg_mana_value, 2023)
    expect(ends).toEqual({ from: { year: 2020, value: 2 }, to: { year: 2022, value: 3 } })
    expect(trendSentence('Mana value', ends)).toBe('Mana value rose from 2 in 2020 to 3 in 2022.')
    const one = trendEnds([year(2020, { avg_mana_value: 2.5 })], (y) => y.avg_mana_value, null)
    expect(trendSentence('Mana value', one)).toBe('Mana value was 2.5 in 2020.')
    expect(
      trendSentence(
        'x',
        trendEnds([], () => 1, null),
      ),
    ).toBeNull()
  })
})

describe('timelineCharts', () => {
  const timeline: AlmanacTimeline = {
    method,
    partial_year: 2021,
    years: [year(2020), year(2021)],
    keyword_trends: [],
  }

  it('lays out every chart, leaving the keyword lines out when there are none', () => {
    const charts = timelineCharts(timeline)
    expect(charts.map((c) => c.key)).toEqual([
      'printings',
      'new-cards',
      'sets',
      'mana-value',
      'colors',
      'creatures',
      'rules-text',
      'keywords',
    ])
    expect(charts[0]!.caption).toBe(
      '2020 printed the most: 10 printings. Across every year, 20% of printings were reprints.',
    )
    expect(charts.find((c) => c.key === 'creatures')!.note).toBe(
      'Averaged over 8 creatures with a numeric power and toughness.',
    )
  })

  it('adds the keyword lines, switchable, when there are keywords', () => {
    const charts = timelineCharts({
      ...timeline,
      keyword_trends: [{ keyword: 'Flying', cards: 3, by_year: [{ year: 2020, cards: 3 }] }],
    })
    expect(charts[charts.length - 1]).toMatchObject({ key: 'keyword-trends', toggleable: true })
  })
})

describe('methodNotes', () => {
  it('words every unit and every exclusion from the payload', () => {
    const notes = methodNotes(method)
    expect(notes.units[0]).toMatch(/^12,345 printings/)
    expect(notes.units[1]).toMatch(/^678 distinct cards/)
    expect(notes.excluded).toHaveLength(7)
    expect(notes.excluded).toContain('non-game layouts: token, art series (4)')
    expect(notes.excluded).toContain('printings not yet released on 2026-12-16 (7)')
  })
})

describe('records', () => {
  it('words a known record and humanises an unknown one', () => {
    expect(recordCopy('most_rulings').title).toBe('Most rulings')
    expect(recordCopy('most_flavour_text')).toEqual({ title: 'Most flavour text', blurb: '' })
    expect(unavailableRecordNote('most_rulings')).toMatch(/rulings haven't been imported/)
  })

  it('splits a value into its figure and unit', () => {
    expect(recordValueParts('characters', 43, null)).toEqual({ figure: '43', unit: 'characters' })
    expect(recordValueParts('pips', 1, null)).toEqual({ figure: '1', unit: 'pip' })
    expect(recordValueParts('mana_value', 16, null)).toEqual({ figure: '16', unit: 'mana value' })
    expect(recordValueParts('year', 1993, '1993-08-05')).toEqual({
      figure: '1993-08-05',
      unit: 'first printed',
    })
    expect(formatRecordValue('weight_class', 2.5, null)).toBe('2.5 weight class')
  })
})

describe('the colour pie', () => {
  const pie: AlmanacColorPie = {
    method,
    available: true,
    totals: { ...noColors, white: 100, blue: 50, green: 10 },
    tags: [
      {
        slug: 'removal',
        label: 'removal',
        description: null,
        cards: 20,
        counts: { ...noColors, white: 15, blue: 5 },
      },
    ],
    missing_tags: [],
  }

  it('reads a row as who gets the effect', () => {
    const [row] = pieRows(pie, 'tag')
    expect(row!.label).toBe('Removal')
    expect(row!.cells.slice(0, 2).map((c) => c.share)).toEqual([0.75, 0.25])
    expect(pieCellLabel(row!, row!.cells[0]!, 'tag')).toBe(
      'Removal: 75% are white (15 of 20 cards)',
    )
  })

  it('reads a column as how much of the colour does it, a colour with no cards a gap', () => {
    const [row] = pieRows(pie, 'color')
    expect(row!.cells.map((c) => c.share)).toEqual([0.15, 0.1, null, null, 0, null, null])
    expect(pieCellLabel(row!, row!.cells[1]!, 'color')).toBe(
      'Blue: 10% of its cards are removal (5 of 50)',
    )
    expect(pieCellLabel(row!, row!.cells[2]!, 'color')).toBe('Removal, Black: no black cards')
  })
})

describe('function tags', () => {
  const tags: AlmanacFunctionTags = {
    method,
    available: true,
    total_tags: 4612,
    cards: 200,
    tagged_cards: 150,
    top: [],
    partial_year: 2022,
    years: [
      { year: 2020, cards: 100 },
      { year: 2021, cards: 50 },
      { year: 2022, cards: 50 },
    ],
    rarities: [
      { key: 'common', cards: 100 },
      { key: 'mythic', cards: 0 },
    ],
    types: [{ key: 'Creature', cards: 80 }],
    trends: [
      {
        slug: 'removal',
        label: 'removal',
        cards: 30,
        by_year: [
          { year: 2020, cards: 10, share: 0.1 },
          { year: 2021, cards: 6, share: 0.12 },
          { year: 2022, cards: 25, share: 0.5 },
        ],
        by_rarity: [
          { key: 'common', cards: 20, share: 0.2 },
          { key: 'mythic', cards: 0, share: 0 },
        ],
        by_type: [{ key: 'Creature', cards: 8, share: 0.1 }],
      },
      {
        slug: 'ramp',
        label: 'ramp',
        cards: 20,
        by_year: [
          { year: 2020, cards: 5, share: 0.05 },
          { year: 2021, cards: 10, share: 0.2 },
          { year: 2022, cards: 0, share: 0 },
        ],
        by_rarity: [
          { key: 'common', cards: 10, share: 0.1 },
          { key: 'mythic', cards: 0, share: 0 },
        ],
        by_type: [{ key: 'Creature', cards: 0, share: 0 }],
      },
    ],
  }

  it('heads the page with the vocabulary and the tagged share', () => {
    expect(functionTagHeadline(tags)).toBe('4,612 function tags · 75% of cards carry at least one')
  })

  it('charts each top tag’s share of new cards, a year with none a gap', () => {
    const span = tagYearSpan({ ...tags, years: [tags.years[0]!, tags.years[2]!] })
    expect(span).toEqual([2020, 2021, 2022])
    expect(tagShareSeries([2019, 2020], tags)[0]).toEqual({
      key: 'removal',
      label: 'Removal',
      values: [null, 0.1],
    })
  })

  it('names the biggest mover between complete years, never the partial one', () => {
    expect(biggestTagMove(tags)).toMatchObject({ slug: 'ramp', first: 2020, last: 2021 })
    expect(tagTrendCaption(tags)).toBe(
      'Of the top tags, ramp moved most from 2020 to 2021: it grew from 5% to 20% of new cards.',
    )
    const oneYear = { ...tags, years: [tags.years[0]!, tags.years[2]!] }
    expect(tagTrendCaption(oneYear)).toBe('In 2020, removal was on 10% of new cards.')
  })

  it('grids the top tags by bucket, a bucket with no cards a gap', () => {
    const grid = tagBucketGrid(tags, 'rarity', (slug) => `/search/${slug}`)
    expect(grid.columns.map((c) => c.label)).toEqual(['Common', 'Mythic'])
    expect(grid.rows[0]!.cells.map((c) => c.share)).toEqual([0.2, null])
    expect(grid.rows[0]!.cells[0]!.label).toBe('Removal: 20% of common cards (20 of 100)')
    expect(grid.rows[0]!.to).toBe('/search/removal')
    expect(grid.footer.cells).toEqual(['100', '0'])
    const types = tagBucketGrid(tags, 'type', (slug) => slug)
    expect(types.columns[0]!.label).toBe('Creature')
  })
})
