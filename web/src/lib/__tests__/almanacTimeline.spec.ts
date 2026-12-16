import { describe, expect, it } from 'vitest'
import type { AlmanacTimeline } from '@/lib/api'
import { CHART_COLORS, OTHER_COLOR } from '@/lib/almanac'
import {
  colorShareSeries,
  keywordSeries,
  peakYear,
  setTypeSeries,
  timelineCharts,
  trendEnds,
  trendSentence,
} from '@/lib/almanacTimeline'
import { method, noColors, year } from './almanacFixtures'

// The timeline page's series, takeaways and chart layout.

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

  it('hands the 100% stack raw colour counts, a year with no non-land cards a gap', () => {
    const series = colorShareSeries([2020, 2021], [year(2020), year(2021, { colors: noColors })])
    const white = series.find((s) => s.key === 'white')!
    // The chart normalises (3 of 4 = 75%) and prints the count beside the share.
    expect(white.values).toEqual([3, null])
    expect(series.find((s) => s.key === 'black')!.values).toEqual([0, null])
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
