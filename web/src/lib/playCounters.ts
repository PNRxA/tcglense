import type {
  PlayCardView,
  PlayDayNight,
  PlayDesignation,
  PlaySeatFlag,
  PlaySeatSnapshot,
  PlayTableState,
} from '@/lib/api/play'

/**
 * The online table's counters, trackers and designations — the vocabulary and the bounds.
 *
 * **Mirrors `api/src/play/types.rs`** (`PLAYER_COUNTERS`, `MAX_PLAYER_COUNTERS`,
 * `MAX_CARD_COUNTERS`, `MAX_COUNTER_NAME`, `MAX_PLAYER_COUNTER_NAME_BYTES`, `Designation`,
 * `SeatFlag`, `DayNight`) and the engine's `player_counter_name` / `counter_name_fits`
 * (`api/src/play/engine/players.rs`). The engine is the authority and re-validates everything;
 * this file exists so the table never offers a button the engine can only refuse (a "−" at
 * zero, a 13th counter, a name it would reject).
 *
 * Deliberately **not** the life counter tool's vocabulary (`lib/lifeCounters.ts`): that tool is
 * a different surface with its own stored columns, and coupling the two would make a change to
 * one a migration for the other.
 */

/** What the table offers first. Never enforced: a player counter's name is free text. */
export const PLAYER_COUNTER_SUGGESTIONS = [
  'poison',
  'energy',
  'experience',
  'rad',
  'ticket',
  'speed',
  'storm',
  'ring',
] as const

/** The engine's `MAX_COUNTER_NAME`: a longer name is refused outright, not truncated. */
export const MAX_COUNTER_NAME = 24
/**
 * The engine's `MAX_PLAYER_COUNTER_NAME_BYTES`: a player counter's name is also at most this
 * many UTF-8 bytes (12 emoji fit, 24 do not).
 */
export const MAX_PLAYER_COUNTER_NAME_BYTES = 48
/** How many distinct (non-zero) player counters one seat may hold at once. */
export const MAX_PLAYER_COUNTERS = 12
/**
 * The engine's `MAX_CARD_COUNTERS`: how many distinct counter names one card may carry. A new
 * name past it is refused; a name the card already carries always still moves.
 */
export const MAX_CARD_COUNTERS = 12

/** How a suggested counter reads when it is a label rather than a key. */
const COUNTER_LABELS: Record<string, string> = {
  poison: 'Poison',
  energy: 'Energy',
  experience: 'Experience',
  rad: 'Rad',
  ticket: 'Tickets',
  speed: 'Speed',
  storm: 'Storm',
  ring: 'Ring tempted',
}

/** A player counter's label: the suggestion's own wording, else the name capitalised. */
export function playerCounterLabel(name: string): string {
  const known = COUNTER_LABELS[name]
  if (known) return known
  return name.charAt(0).toUpperCase() + name.slice(1)
}

/** Rust's `char::is_control`: C0 controls, DEL and the C1 range. */
function hasControlChar(raw: string): boolean {
  for (const ch of raw) {
    const code = ch.codePointAt(0) ?? 0
    if (code <= 0x1f || (code >= 0x7f && code <= 0x9f)) return true
  }
  return false
}

/**
 * The engine's `counter_name_fits`: 1..=24 characters, at most 48 UTF-8 bytes, no control
 * character — the bounds a player counter's name (after normalising) and a name **new** on a
 * card are both held to. Checks only: a card counter's name is sent as typed (trimmed), its
 * case kept.
 */
export function counterNameFits(name: string): boolean {
  if (hasControlChar(name)) return false
  const length = [...name].length
  if (length < 1 || length > MAX_COUNTER_NAME) return false
  return new TextEncoder().encode(name).length <= MAX_PLAYER_COUNTER_NAME_BYTES
}

/**
 * The engine's `player_counter_name`, client-side: whitespace trimmed and collapsed,
 * lowercased, 1..=24 characters and at most 48 UTF-8 bytes, no control characters — or `null`
 * for a name it would refuse.
 */
export function normalizeCounterName(raw: string): string | null {
  // Checked on the raw text too: collapsing whitespace would swallow a tab or a newline.
  if (hasControlChar(raw)) return null
  const name = raw.trim().split(/\s+/).join(' ').toLowerCase()
  return counterNameFits(name) ? name : null
}

/**
 * Whether a card may take a step of counter `name` (omitted: some name it doesn't carry yet) —
 * one it already carries always moves; a new one only while the card carries fewer than
 * {@link MAX_CARD_COUNTERS} names.
 */
export function canAddCardCounter(card: Pick<PlayCardView, 'counters'>, name?: string): boolean {
  if (name !== undefined && (card.counters[name] ?? 0) > 0) return true
  return Object.values(card.counters).filter((value) => value !== 0).length < MAX_CARD_COUNTERS
}

/** One player counter as a row: poison first, then the suggestions' order, then by name. */
export interface PlayerCounterRow {
  name: string
  label: string
  value: number
}

function counterRank(name: string): number {
  const index = (PLAYER_COUNTER_SUGGESTIONS as readonly string[]).indexOf(name)
  return index < 0 ? PLAYER_COUNTER_SUGGESTIONS.length : index
}

/** A seat's non-zero player counters, in display order. */
export function playerCounterRows(seat: Pick<PlaySeatSnapshot, 'counters'>): PlayerCounterRow[] {
  return Object.entries(seat.counters)
    .filter(([, value]) => value !== 0)
    .sort(([a], [b]) => counterRank(a) - counterRank(b) || a.localeCompare(b))
    .map(([name, value]) => ({ name, label: playerCounterLabel(name), value }))
}

/** Whether a seat may start tracking one more counter (an existing one always still moves). */
export function canAddPlayerCounter(seat: Pick<PlaySeatSnapshot, 'counters'>): boolean {
  return playerCounterRows(seat).length < MAX_PLAYER_COUNTERS
}

/** The suggestions this seat isn't tracking yet — the quick-add buttons. */
export function missingSuggestions(seat: Pick<PlaySeatSnapshot, 'counters'>): string[] {
  return PLAYER_COUNTER_SUGGESTIONS.filter((name) => !(seat.counters[name] ?? 0))
}

export const DESIGNATION_LABELS: Record<PlayDesignation, string> = {
  monarch: 'Monarch',
  initiative: 'Initiative',
}

export const SEAT_FLAG_LABELS: Record<PlaySeatFlag, string> = {
  citys_blessing: "City's blessing",
}

export const DAY_NIGHT_LABELS: Record<PlayDayNight, string> = {
  day: 'Day',
  night: 'Night',
}

/** The designations `seatId` holds, in a fixed order. */
export function designationsHeldBy(table: PlayTableState, seatId: number): PlayDesignation[] {
  const out: PlayDesignation[] = []
  if (table.monarch === seatId) out.push('monarch')
  if (table.initiative === seatId) out.push('initiative')
  return out
}

/** One chip of a seat's public markers. `tone` picks the token, never a palette class. */
export interface SeatMarker {
  key: string
  /** What the chip says. */
  text: string
  /** A shorter wording for a one-line strip (the phone's opponent chips). */
  short: string
  /** What a screen reader hears (name + value — never colour alone). */
  label: string
  tone: 'designation' | 'poison' | 'counter'
}

/**
 * Everything public a seat carries beyond life, as chips in display order: poison, the
 * designations it holds, its flags, then its other player counters. `counters: false` leaves the
 * counters out — the own-seat panel lists them as steppers instead.
 */
export function seatMarkers(
  seat: Pick<PlaySeatSnapshot, 'id' | 'counters' | 'flags'>,
  table: PlayTableState | null,
  opts: { counters?: boolean } = {},
): SeatMarker[] {
  const counters: SeatMarker[] = []
  if (opts.counters !== false) {
    for (const row of playerCounterRows(seat)) {
      const text = `${row.value} ${row.name}`
      counters.push({
        key: `c:${row.name}`,
        text,
        short: text,
        label: `${row.label}: ${row.value}`,
        tone: row.name === 'poison' ? 'poison' : 'counter',
      })
    }
  }
  // Poison leads whatever else the seat holds: it is the one that ends a game, and a strip
  // that folds past a few chips must never fold it away.
  const out: SeatMarker[] = counters.filter((marker) => marker.tone === 'poison')
  for (const designation of table ? designationsHeldBy(table, seat.id) : []) {
    const text = DESIGNATION_LABELS[designation]
    const short = designation === 'initiative' ? 'Init.' : text
    out.push({ key: `d:${designation}`, text, short, label: text, tone: 'designation' })
  }
  for (const flag of seat.flags ?? []) {
    const text = SEAT_FLAG_LABELS[flag] ?? flag
    const short = flag === 'citys_blessing' ? 'Blessing' : text
    out.push({ key: `f:${flag}`, text, short, label: text, tone: 'designation' })
  }
  out.push(...counters.filter((marker) => marker.tone !== 'poison'))
  return out
}

/** Twice the casts: the commander tax a card carries. */
export function commanderTax(card: Pick<PlayCardView, 'commander_casts'>): number {
  return 2 * (card.commander_casts ?? 0)
}

/**
 * Whether a card carries anything worth a hint on a pile (counters, or recorded casts). A
 * face-down card in exile never does: the engine clears its counters as it goes face down and
 * refuses `counter` / `commander_cast` on it, and the view scrubs both for a seat that may not
 * look — so even a stale count must not make the pile single it out.
 */
export function cardHasMarks(
  card: Pick<PlayCardView, 'counters' | 'commander_casts'> &
    Partial<Pick<PlayCardView, 'zone' | 'face_down'>>,
): boolean {
  if (card.zone === 'exile' && card.face_down) return false
  return (
    (card.commander_casts ?? 0) > 0 || Object.values(card.counters).some((value) => value !== 0)
  )
}
