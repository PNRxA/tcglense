import type { LifePlayStats, LifeWinRecord } from '@/lib/api'

// A filled-in play-stats answer for the page's unit and component tests.
const record = (games: number, wins = 0): LifeWinRecord => ({
  games,
  wins,
  losses: games - wins,
  draws: 0,
  win_rate: games ? wins / games : null,
})

export function playStats(over: Partial<LifePlayStats> = {}): LifePlayStats {
  return {
    tracked: {
      games: 3,
      timed_games: 3,
      average_seconds: 2700,
      median_seconds: 2400,
      longest_seconds: 5400,
      first_played_at: '2026-01-05T12:00:00Z',
      last_played_at: '2026-03-05T12:00:00Z',
      by_month: [
        { month: '2026-01', games: 2 },
        { month: '2026-02', games: 0 },
        { month: '2026-03', games: 1 },
      ],
      by_pod_size: [{ players: 4, games: 3 }],
      by_format: [{ format: 'Commander', games: 3 }],
    },
    your_decks: {
      summary: record(3, 1),
      tables: 3,
      shared_table_games: 0,
      by_commander: [
        {
          commanders: [
            { card_id: 'a', name: 'Thrasios' },
            { card_id: 'b', name: 'Tymna' },
          ],
          decks: 2,
          record: record(2, 1),
        },
        { commanders: [], decks: 1, record: record(1) },
      ],
      by_seat: [{ position: 0, record: record(3, 1) }],
      by_pod_size: [{ players: 4, record: record(3, 1) }],
      by_format: [{ format: null, record: record(3, 1) }],
    },
    combat: {
      games: 2,
      damage_dealt: 30,
      damage_taken: 21,
      dealt_per_game: 15,
      taken_per_game: 10.5,
      knockouts: 1,
      losses: { commander_damage: 1, poison: 0, life: 1, not_recorded: 0 },
      lethal_sources: [{ name: 'Bob', playing: 'Edgar', knockouts: 1 }],
      lethal_sources_total: 1,
    },
    ...over,
  }
}
