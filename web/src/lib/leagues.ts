import type {
  League,
  LeagueDeckRecord,
  LeagueDetail,
  LeagueMatch,
  LeagueMatchSeat,
  LeagueStanding,
} from '@/lib/api'
import type { LeagueMatchState } from '@/lib/api/leagues'
import { winRateLabel } from '@/lib/lifeSeries'

/**
 * The league tracker's pure presentation rules — formatting, the match-state chip, and whether
 * the next round can be drawn — kept out of the components so they are pinned by unit tests and
 * every surface (standings, deck records, the round cards) says the same thing.
 */

/** Pairing bounds, mirrored from the API's validators (`leagues/mod.rs`). */
export const LEAGUE_POD_SIZE_MIN = 2
export const LEAGUE_POD_SIZE_MAX = 12
export const LEAGUE_POINTS_MAX = 100
export const LEAGUE_MAX_PLAYERS = 64
export const LEAGUE_PLAYER_NAME_MAX = 60
export const LEAGUE_NAME_MAX = 200

/** The league header as a settings form holds it — every field present, so inputs bind directly. */
export interface LeagueSettingsForm {
  name: string
  format: string
  podSize: number
  startingLife: number
  winPoints: number
  drawPoints: number
  lossPoints: number
}

/** What the player dialog saves: a name and the default link (a deck xor a commander, or none). */
export interface LeaguePlayerForm {
  name: string
  deck_id: number | null
  commander_card_id: string | null
}

/** What a missing number reads as — never `0%`, which would claim a record nobody has. */
export const NO_RATE = '—'

/** A win rate as a whole percentage; `null` (no games played) is a dash, never `0%`. */
export function leagueWinRate(rate: number | null): string {
  return winRateLabel(rate) ?? NO_RATE
}

/** `W–L–D`, always all three so a column of records lines up. */
export function recordText(row: { wins: number; losses: number; draws: number }): string {
  return `${row.wins}–${row.losses}–${row.draws}`
}

/** The chip a match's derived state renders as: a label and a token tone. */
export interface MatchStateChip {
  label: string
  /**
   * A design-system token (docs/design-system.md): `info` for "ready to play", `warning` for
   * "unfinished", `success` for done, `muted` for a bye, which is no game at all.
   */
  tone: 'info' | 'warning' | 'success' | 'muted'
}

const STATE_CHIPS: Record<LeagueMatchState, MatchStateChip> = {
  pending: { label: 'Not started', tone: 'info' },
  active: { label: 'In progress', tone: 'warning' },
  finished: { label: 'Finished', tone: 'success' },
  bye: { label: 'Bye', tone: 'muted' },
}

/** The chip for a match state. An unknown state (a newer server) reads as its own word. */
export function matchStateChip(state: string): MatchStateChip {
  return STATE_CHIPS[state as LeagueMatchState] ?? { label: state, tone: 'muted' }
}

/** The chip-idiom classes for a tone — tokens only, never a palette literal. */
export function toneClasses(tone: MatchStateChip['tone']): string {
  switch (tone) {
    case 'info':
      return 'bg-info/15 text-info border-info/40'
    case 'warning':
      return 'bg-warning/15 text-warning border-warning/40'
    case 'success':
      return 'bg-success/15 text-success border-success/40'
    default:
      return 'bg-muted text-muted-foreground border-border'
  }
}

/** The seat that won a finished match, if one did (a draw has none). */
export function matchWinner(match: LeagueMatch): LeagueMatchSeat | null {
  if (match.state !== 'finished') return null
  return match.players.find((seat) => seat.result === 'win') ?? null
}

/** Whether a finished match was drawn across the table. */
export function matchDrawn(match: LeagueMatch): boolean {
  return (
    match.state === 'finished' &&
    !matchWinner(match) &&
    match.players.some((seat) => seat.result === 'draw')
  )
}

/** The match's game exists (it can be opened). */
export function matchHasGame(match: LeagueMatch): boolean {
  return match.session_id !== null && (match.state === 'active' || match.state === 'finished')
}

/** Members not dropped — the ones a round pairs. */
export function activePlayerCount(detail: LeagueDetail): number {
  return detail.players.filter((player) => !player.dropped).length
}

/** A league refuses roster / round / match writes once finished. */
export function isLeagueFinished(league: League): boolean {
  return league.status === 'finished'
}

/**
 * Why the next round can't be drawn right now, or `null` when it can. Mirrors the server's
 * refusals (a finished league is 409, an unfinished latest round 409, fewer than two active
 * members 422) so the control is disabled with a reason instead of failing on click.
 */
export function pairBlockedReason(detail: LeagueDetail): string | null {
  if (isLeagueFinished(detail.league)) return 'This league is finished — reopen it to pair a round.'
  if (activePlayerCount(detail) < 2) return 'Pairing needs at least two active players.'
  const latest = detail.rounds[detail.rounds.length - 1]
  if (latest) {
    const open = latest.matches.filter((m) => m.state === 'pending' || m.state === 'active')
    if (open.length) {
      return (
        `Round ${latest.round} still has ${open.length} ` +
        `${open.length === 1 ? 'game' : 'games'} to finish — finish or delete ` +
        `${open.length === 1 ? 'it' : 'them'} first.`
      )
    }
  }
  return null
}

/** The next round number a pairing would draw. */
export function nextRoundNumber(detail: LeagueDetail): number {
  return (detail.rounds[detail.rounds.length - 1]?.round ?? 0) + 1
}

/** The rounds a hand-made table or an attached game can be filed under: each one so far + the next. */
export function roundChoices(detail: LeagueDetail): number[] {
  return [...detail.rounds.map((round) => round.round), nextRoundNumber(detail)]
}

/** Where a hand-made table or an attached game goes by default — the server's: the latest round. */
export function defaultRound(detail: LeagueDetail): number {
  return detail.rounds[detail.rounds.length - 1]?.round ?? 1
}

/** The life games already filed in this league, so the attach picker can leave them out. */
export function attachedSessionIds(detail: LeagueDetail): Set<number> {
  const ids = new Set<number>()
  for (const round of detail.rounds) {
    for (const match of round.matches) if (match.session_id !== null) ids.add(match.session_id)
  }
  return ids
}

/** Whether a member sits at any match (a bye included) — the server refuses to remove them. */
export function playerInAnyMatch(detail: LeagueDetail, playerId: number): boolean {
  return detail.rounds.some((round) =>
    round.matches.some((match) => match.players.some((seat) => seat.league_player_id === playerId)),
  )
}

/** A deck record's label: the deck, else the commander, else "Unknown deck". */
export function deckRecordLabel(record: LeagueDeckRecord): string {
  return record.deck_name ?? record.commander_name ?? 'Unknown deck'
}

/** Where a deck record leads: its deck page, the commander's card (in the card modal), or nowhere. */
export type DeckRecordTarget = { kind: 'deck'; to: string } | { kind: 'card'; id: string } | null

/**
 * Where a deck record links: the deck page (the life deck stats' link), else the commander's
 * card — opened in the card-detail modal over the league page, so it carries the card id rather
 * than a path; `null` for an unknown deck (a deleted one included).
 */
export function deckRecordTarget(game: string, record: LeagueDeckRecord): DeckRecordTarget {
  if (record.deck_id !== null) {
    return { kind: 'deck', to: `/decks/${encodeURIComponent(game)}/${record.deck_id}` }
  }
  if (record.commander_card_id !== null) return { kind: 'card', id: record.commander_card_id }
  return null
}

/** A standings row's player label, flagging a dropped member. */
export function standingName(row: LeagueStanding): string {
  return row.dropped ? `${row.name} (dropped)` : row.name
}

/** The league's scoring as "3 / 1 / 0" (win / draw / loss). */
export function scoringText(league: League): string {
  return `${league.win_points} / ${league.draw_points} / ${league.loss_points}`
}

/** One line under a league's name: format, pod size and starting life. */
export function leagueSummary(league: League): string {
  const parts = [league.format, `pods of ${league.pod_size}`, `${league.starting_life} life`]
  return parts.filter(Boolean).join(' · ')
}

/**
 * Turn a typed roster ("one name per line, or commas") into names: trimmed, blanks dropped, and
 * case-insensitive repeats removed — the server's uniqueness rule, applied before the 422.
 */
export function parseRosterNames(text: string): string[] {
  const seen = new Set<string>()
  const names: string[] = []
  for (const raw of text.split(/[\n,]/)) {
    const name = raw.trim()
    const key = name.toLowerCase()
    if (!name || seen.has(key)) continue
    seen.add(key)
    names.push(name)
  }
  return names
}

/** An API error message as a sentence (the server answers in lower case). */
export function errorSentence(message: string): string {
  const text = message.trim()
  if (!text) return 'Something went wrong.'
  const capped = text.charAt(0).toUpperCase() + text.slice(1)
  return /[.!?]$/.test(capped) ? capped : `${capped}.`
}
