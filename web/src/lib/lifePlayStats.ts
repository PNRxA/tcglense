import type { DeckCommander, LifePlayStats, LifeWinRecord } from '@/lib/api'
import { durationLabel } from '@/lib/lifeSeries'

// Pure formatting for the play-stats page (`GET /api/tools/{game}/life/stats`).
//
// The page keeps the server's two scopes apart: "games you tracked" (every finished game, no seat
// is "you") and "seats playing your decks" (the per-deck record's seats). Everything here is a
// label or a shape for one of those — no stat is re-derived on the client.

/** One labelled win/loss row, the shape every breakdown table renders. */
export interface WinRecordRow {
  key: string
  label: string
  /** A secondary line under the label (e.g. "2 decks"), or null. */
  detail: string | null
  record: LifeWinRecord
}

/** Whether there is anything to show at all — no finished game means the empty state. */
export function hasPlayStats(stats: LifePlayStats | undefined): stats is LifePlayStats {
  return !!stats && stats.tracked.games > 0
}

/** Tracked seconds as "38m" / "1h 04m", or an em dash when there is none. */
export function secondsLabel(seconds: number | null): string {
  return seconds === null ? '—' : durationLabel(seconds * 1000)
}

const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec']

/** `2026-03` as "Mar 2026" (`short`: "Mar"). Anything unparseable is returned as is. */
export function monthLabel(month: string, short = false): string {
  const match = /^(\d{4})-(\d{2})$/.exec(month)
  const name = match ? MONTHS[Number(match[2]) - 1] : undefined
  if (!match || !name) return month
  return short ? name : `${name} ${match[1]}`
}

/** A command zone as one name ("Thrasios / Tymna"); an empty zone is "No commander". */
export function commanderLabel(commanders: DeckCommander[]): string {
  return commanders.length ? commanders.map((c) => c.name).join(' / ') : 'No commander'
}

/** A format label, with null shown as "No format". */
export function formatLabel(format: string | null): string {
  return format ?? 'No format'
}

/** Seat order at the table (0-based) as "Seat 1" — seat order, not turn order. */
export function seatLabel(position: number): string {
  return `Seat ${position + 1}`
}

/** "3 players" / "1 player". */
export function podLabel(players: number): string {
  return `${players} ${players === 1 ? 'player' : 'players'}`
}

/** "1 game" / "4 games". */
export function gamesLabel(games: number): string {
  return `${games} ${games === 1 ? 'game' : 'games'}`
}

/** An average to one decimal place, or an em dash. */
export function averageLabel(value: number | null): string {
  return value === null ? '—' : value.toFixed(1)
}

/** The four "your decks" breakdowns as labelled rows, in the server's order. */
export function breakdownRows(stats: LifePlayStats) {
  const ours = stats.your_decks
  return {
    commander: ours.by_commander.map(
      (row): WinRecordRow => ({
        key: row.commanders.map((c) => c.card_id).join('+') || 'none',
        label: commanderLabel(row.commanders),
        detail: row.decks === 1 ? null : `${row.decks} decks`,
        record: row.record,
      }),
    ),
    seat: ours.by_seat.map(
      (row): WinRecordRow => ({
        key: String(row.position),
        label: seatLabel(row.position),
        detail: null,
        record: row.record,
      }),
    ),
    pod: ours.by_pod_size.map(
      (row): WinRecordRow => ({
        key: String(row.players),
        label: podLabel(row.players),
        detail: null,
        record: row.record,
      }),
    ),
    format: ours.by_format.map(
      (row): WinRecordRow => ({
        key: row.format ?? '',
        label: formatLabel(row.format),
        detail: null,
        record: row.record,
      }),
    ),
  }
}

/** One loss cause, its count, and its share of the losses (0..1, or 0 with no losses). */
export interface LossCauseRow {
  key: 'commander_damage' | 'poison' | 'life' | 'not_recorded'
  label: string
  count: number
  share: number
}

/** The loss causes in the server's precedence order, with shares for a bar. */
export function lossCauseRows(stats: LifePlayStats): LossCauseRow[] {
  const losses = stats.combat.losses
  const total = losses.commander_damage + losses.poison + losses.life + losses.not_recorded
  const row = (key: LossCauseRow['key'], label: string, count: number): LossCauseRow => ({
    key,
    label,
    count,
    share: total > 0 ? count / total : 0,
  })
  return [
    row('commander_damage', 'Commander damage', losses.commander_damage),
    row('poison', 'Poison', losses.poison),
    row('life', 'Life total', losses.life),
    row('not_recorded', 'Not recorded', losses.not_recorded),
  ]
}

/** A month bar: its label and height as a share of the busiest month (0..1). */
export interface MonthBar {
  month: string
  label: string
  games: number
  height: number
}

/** The games-per-month series as bars, scaled to the busiest month; at most `limit` (newest). */
export function monthBars(stats: LifePlayStats, limit = 24): MonthBar[] {
  const series = stats.tracked.by_month.slice(-limit)
  const peak = Math.max(0, ...series.map((m) => m.games))
  return series.map((m) => ({
    month: m.month,
    label: monthLabel(m.month),
    games: m.games,
    height: peak > 0 ? m.games / peak : 0,
  }))
}
