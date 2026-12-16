import { describe, expect, it } from 'vitest'
import { playStats } from './lifePlayStatsFixture'
import {
  breakdownRows,
  commanderLabel,
  hasPlayStats,
  lossCauseRows,
  monthBars,
  monthLabel,
  seatLabel,
  secondsLabel,
} from '@/lib/lifePlayStats'

describe('lifePlayStats', () => {
  it('treats no finished game as empty, not as a page of zeros', () => {
    expect(hasPlayStats(undefined)).toBe(false)
    expect(hasPlayStats(playStats({ tracked: { ...playStats().tracked, games: 0 } }))).toBe(false)
    expect(hasPlayStats(playStats())).toBe(true)
  })

  it('formats durations, months and seats', () => {
    expect(secondsLabel(null)).toBe('—')
    expect(secondsLabel(2700)).toBe('45m')
    expect(secondsLabel(5400)).toBe('1h 30m')
    expect(monthLabel('2026-03')).toBe('Mar 2026')
    expect(monthLabel('2026-03', true)).toBe('Mar')
    expect(monthLabel('garbage')).toBe('garbage')
    // Seat order is shown 1-based.
    expect(seatLabel(0)).toBe('Seat 1')
  })

  it('names partners together and the empty command zone as no commander', () => {
    expect(
      commanderLabel([
        { card_id: 'a', name: 'Thrasios' },
        { card_id: 'b', name: 'Tymna' },
      ]),
    ).toBe('Thrasios / Tymna')
    expect(commanderLabel([])).toBe('No commander')
    const rows = breakdownRows(playStats())
    expect(rows.commander.map((r) => [r.key, r.label, r.detail])).toEqual([
      ['a+b', 'Thrasios / Tymna', '2 decks'],
      ['none', 'No commander', null],
    ])
    expect(rows.format[0]!.label).toBe('No format')
    expect(rows.pod[0]!.label).toBe('4 players')
  })

  it('keeps the loss causes in precedence order with shares', () => {
    const rows = lossCauseRows(playStats())
    expect(rows.map((r) => r.key)).toEqual(['commander_damage', 'poison', 'life', 'not_recorded'])
    expect(rows.map((r) => r.share)).toEqual([0.5, 0, 0.5, 0])
    const none = lossCauseRows(
      playStats({
        combat: {
          ...playStats().combat,
          losses: { commander_damage: 0, poison: 0, life: 0, not_recorded: 0 },
        },
      }),
    )
    expect(none.every((r) => r.share === 0)).toBe(true)
  })

  it('scales month bars to the busiest month and keeps zero months', () => {
    const bars = monthBars(playStats())
    expect(bars.map((b) => [b.month, b.height])).toEqual([
      ['2026-01', 1],
      ['2026-02', 0],
      ['2026-03', 0.5],
    ])
    expect(monthBars(playStats(), 2).map((b) => b.month)).toEqual(['2026-02', '2026-03'])
  })
})
