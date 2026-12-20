import { describe, expect, it } from 'vitest'
import type { League, LeagueDeckRecord, LeagueDetail, LeagueMatch } from '@/lib/api'
import {
  attachedSessionIds,
  deckRecordLabel,
  deckRecordTarget,
  defaultRound,
  errorSentence,
  leagueSummary,
  leagueWinRate,
  matchDrawn,
  matchStateChip,
  matchWinner,
  nextRoundNumber,
  pairBlockedReason,
  parseRosterNames,
  playerInAnyMatch,
  recordText,
  roundChoices,
  toneClasses,
} from '@/lib/leagues'

function league(over: Partial<League> = {}): League {
  return {
    id: 1,
    game: 'mtg',
    name: 'Thursday',
    format: 'Commander',
    pod_size: 4,
    starting_life: 40,
    win_points: 3,
    draw_points: 1,
    loss_points: 0,
    status: 'active',
    player_count: 0,
    round_count: 0,
    match_count: 0,
    finished_match_count: 0,
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-01T00:00:00Z',
    ...over,
  }
}

function match(over: Partial<LeagueMatch> = {}): LeagueMatch {
  return {
    id: 1,
    round: 1,
    table_number: 1,
    state: 'pending',
    session_id: null,
    players: [
      { league_player_id: 1, name: 'Ada', result: null, life: null },
      { league_player_id: 2, name: 'Bo', result: null, life: null },
    ],
    ...over,
  }
}

function detail(over: Partial<LeagueDetail> = {}): LeagueDetail {
  return {
    league: league(),
    players: [1, 2, 3].map((id) => ({
      id,
      position: id - 1,
      name: `P${id}`,
      deck_id: null,
      deck_name: null,
      commander_card_id: null,
      commander_name: null,
      dropped: false,
    })),
    standings: [],
    rounds: [],
    decks: [],
    ...over,
  }
}

function record(over: Partial<LeagueDeckRecord> = {}): LeagueDeckRecord {
  return {
    league_player_id: 1,
    player_name: 'Ada',
    deck_id: null,
    deck_name: null,
    commander_card_id: null,
    commander_name: null,
    played: 0,
    wins: 0,
    losses: 0,
    draws: 0,
    win_rate: null,
    ...over,
  }
}

describe('leagueWinRate', () => {
  it('renders no games as a dash, never 0%', () => {
    expect(leagueWinRate(null)).toBe('—')
    expect(leagueWinRate(0)).toBe('0%')
    expect(leagueWinRate(2 / 3)).toBe('67%')
  })
})

describe('recordText', () => {
  it('always spells all three numbers', () => {
    expect(recordText({ wins: 2, losses: 1, draws: 0 })).toBe('2–1–0')
  })
})

describe('matchStateChip', () => {
  it('maps every state to a token tone', () => {
    expect(matchStateChip('pending')).toEqual({ label: 'Not started', tone: 'info' })
    expect(matchStateChip('active')).toEqual({ label: 'In progress', tone: 'warning' })
    expect(matchStateChip('finished')).toEqual({ label: 'Finished', tone: 'success' })
    expect(matchStateChip('bye')).toEqual({ label: 'Bye', tone: 'muted' })
    expect(matchStateChip('mystery').tone).toBe('muted')
  })

  it('builds the chip idiom from tokens, never palette literals', () => {
    for (const tone of ['info', 'warning', 'success', 'muted'] as const) {
      expect(toneClasses(tone)).not.toMatch(/emerald|amber|red-|green-|sky-|blue-/)
    }
    expect(toneClasses('success')).toContain('bg-success/15')
  })
})

describe('matchWinner / matchDrawn', () => {
  it('names the winner of a finished match only', () => {
    const won = match({
      state: 'finished',
      session_id: 9,
      players: [
        { league_player_id: 1, name: 'Ada', result: 'loss', life: 0 },
        { league_player_id: 2, name: 'Bo', result: 'win', life: 12 },
      ],
    })
    expect(matchWinner(won)?.name).toBe('Bo')
    expect(matchDrawn(won)).toBe(false)
    expect(matchWinner({ ...won, state: 'active' })).toBeNull()
  })

  it('reads a table of draws as drawn', () => {
    const drawn = match({
      state: 'finished',
      session_id: 9,
      players: [
        { league_player_id: 1, name: 'Ada', result: 'draw', life: 3 },
        { league_player_id: 2, name: 'Bo', result: 'draw', life: 3 },
      ],
    })
    expect(matchWinner(drawn)).toBeNull()
    expect(matchDrawn(drawn)).toBe(true)
  })
})

describe('pairBlockedReason', () => {
  it('allows the first round with two active players', () => {
    expect(pairBlockedReason(detail())).toBeNull()
  })

  it('refuses a finished league', () => {
    expect(pairBlockedReason(detail({ league: league({ status: 'finished' }) }))).toMatch(
      /finished/,
    )
  })

  it('refuses with fewer than two active players', () => {
    const d = detail()
    d.players = d.players.map((p) => ({ ...p, dropped: p.id !== 1 }))
    expect(pairBlockedReason(d)).toMatch(/two active players/)
  })

  it('refuses while the latest round has a pending or active table', () => {
    const d = detail({
      rounds: [
        {
          round: 2,
          matches: [
            match({ state: 'finished', session_id: 1 }),
            match({ id: 2, state: 'active', session_id: 2 }),
          ],
        },
      ],
    })
    expect(pairBlockedReason(d)).toBe(
      'Round 2 still has 1 game to finish — finish or delete it first.',
    )
  })

  it('allows the next round once the latest is all finished or byes', () => {
    const d = detail({
      rounds: [
        {
          round: 1,
          matches: [
            match({ state: 'finished', session_id: 1 }),
            match({ id: 2, state: 'bye', players: [match().players[0]!] }),
          ],
        },
      ],
    })
    expect(pairBlockedReason(d)).toBeNull()
    expect(nextRoundNumber(d)).toBe(2)
  })
})

describe('rounds and matches', () => {
  const d = detail({
    rounds: [
      { round: 1, matches: [match({ state: 'finished', session_id: 11 })] },
      { round: 2, matches: [match({ id: 2, players: [match().players[0]!], state: 'bye' })] },
    ],
  })

  it('offers each round so far plus a new one, defaulting to the latest', () => {
    expect(roundChoices(d)).toEqual([1, 2, 3])
    expect(defaultRound(d)).toBe(2)
    expect(roundChoices(detail())).toEqual([1])
    expect(defaultRound(detail())).toBe(1)
  })

  it('collects the games already filed in the league', () => {
    expect([...attachedSessionIds(d)]).toEqual([11])
  })

  it('knows who has sat at a table, a bye included', () => {
    expect(playerInAnyMatch(d, 1)).toBe(true)
    expect(playerInAnyMatch(d, 3)).toBe(false)
  })
})

describe('deck records', () => {
  it('labels and links a deck, else a commander, else unknown', () => {
    const deck = record({ deck_id: 5, deck_name: 'Atraxa' })
    expect(deckRecordLabel(deck)).toBe('Atraxa')
    expect(deckRecordTarget('mtg', deck)).toEqual({ kind: 'deck', to: '/decks/mtg/5' })

    const commander = record({ commander_card_id: 'abc', commander_name: 'Edgar' })
    expect(deckRecordLabel(commander)).toBe('Edgar')
    expect(deckRecordTarget('mtg', commander)).toEqual({ kind: 'card', id: 'abc' })

    expect(deckRecordLabel(record())).toBe('Unknown deck')
    expect(deckRecordTarget('mtg', record())).toBeNull()

    // A deck wins over a commander when a record carries both.
    const both = record({ deck_id: 5, commander_card_id: 'abc' })
    expect(deckRecordTarget('mtg', both)).toEqual({ kind: 'deck', to: '/decks/mtg/5' })
  })
})

describe('parseRosterNames', () => {
  it('splits lines and commas, trims, and drops blanks and case-insensitive repeats', () => {
    expect(parseRosterNames(' Ada\nbo, Cy\n\nada\n  BO ')).toEqual(['Ada', 'bo', 'Cy'])
  })
})

describe('text helpers', () => {
  it('summarises a league', () => {
    expect(leagueSummary(league())).toBe('Commander · pods of 4 · 40 life')
    expect(leagueSummary(league({ format: null, pod_size: 2, starting_life: 20 }))).toBe(
      'pods of 2 · 20 life',
    )
  })

  it("turns the server's message into a sentence", () => {
    expect(errorSentence('this game is already a league match')).toBe(
      'This game is already a league match.',
    )
    expect(errorSentence('Done!')).toBe('Done!')
    expect(errorSentence('  ')).toBe('Something went wrong.')
  })
})
