import { describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import PlayStatsCombat from '../PlayStatsCombat.vue'
import PlayStatsDecks from '../PlayStatsDecks.vue'
import WinRecordTable from '../WinRecordTable.vue'
import { breakdownRows, lossCauseRows } from '@/lib/lifePlayStats'
import { playStats } from '@/lib/__tests__/lifePlayStatsFixture'
import { WIN_RATE_MIN_GAMES } from '@/lib/lifeLayout'

describe('WinRecordTable', () => {
  it('quotes a rate only with enough games, and never as 0% for none', () => {
    const wrapper = mount(WinRecordTable, {
      props: {
        heading: 'Seat',
        caption: "Your decks' record by seat",
        rows: [
          {
            key: '0',
            label: 'Seat 1',
            detail: null,
            record: { games: WIN_RATE_MIN_GAMES, wins: 2, losses: 3, draws: 0, win_rate: 0.4 },
          },
          {
            key: '1',
            label: 'Seat 2',
            detail: '2 decks',
            record: { games: 1, wins: 0, losses: 1, draws: 0, win_rate: 0 },
          },
        ],
      },
    })
    const rows = wrapper.findAll('tbody tr')
    expect(rows[0]!.text()).toContain('40%')
    expect(rows[0]!.text()).toContain('2–3–0')
    expect(rows[1]!.text()).toContain('too few games')
    expect(rows[1]!.text()).not.toContain('0%')
    expect(rows[1]!.text()).toContain('2 decks')
    const caption = wrapper.find('table caption')
    expect(caption.text()).toBe("Your decks' record by seat")
    expect(caption.classes()).toContain('sr-only')
  })
})

describe('PlayStatsDecks', () => {
  it('says seat order is not turn order and caveats a shared table', () => {
    const stats = playStats()
    stats.your_decks.shared_table_games = 1
    const wrapper = mount(PlayStatsDecks, {
      props: { decks: stats.your_decks, breakdowns: breakdownRows(stats) },
    })
    expect(wrapper.text()).toContain('not turn order')
    expect(wrapper.text()).toContain('more than one of your decks')
    expect(wrapper.text()).toContain('Thrasios / Tymna')
  })

  it('shows a friendly empty state when no deck has played', () => {
    const stats = playStats()
    stats.your_decks.summary = { games: 0, wins: 0, losses: 0, draws: 0, win_rate: null }
    const wrapper = mount(PlayStatsDecks, {
      props: { decks: stats.your_decks, breakdowns: breakdownRows(stats) },
    })
    expect(wrapper.text()).toContain('None of your decks has a finished game yet')
    expect(wrapper.find('table').exists()).toBe(false)
  })
})

describe('PlayStatsCombat', () => {
  it('lists who dealt lethal damage and says life/poison losses have no source', () => {
    const stats = playStats()
    stats.combat.lethal_sources.push({ name: null, playing: null, knockouts: 1 })
    stats.combat.lethal_sources_total = 4
    const wrapper = mount(PlayStatsCombat, {
      props: { combat: stats.combat, lossCauses: lossCauseRows(stats) },
    })
    const text = wrapper.text()
    expect(text).toContain('Bob')
    expect(text).toContain('playing Edgar')
    expect(text).toContain('A player who left the table')
    expect(text).toContain('And 2 more.')
    expect(text).toContain("don't record who caused")
    expect(text).toContain('15.0')
  })
})
