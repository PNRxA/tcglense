import type { LocationQuery } from 'vue-router'
import type {
  TradeLine,
  TradeMatches,
  TradeMode,
  TradeSideTotals,
  TradeSuggestion,
} from '@/lib/api'

// The trade matcher's pure half: reading a pasted handle, the page's URL state, and the
// wording of what the server worked out — stated once here so the page, its panels and the
// tests can't disagree. Money arrives as canonical USD strings; callers hand in their display
// formatter (the currency store's `formatUsd`), which returns `null` for an unpriced value.

export type FormatUsd = (raw: string | null | undefined) => string | null

/** The two matching modes, worded for the page's toggle. The server's default is `card`. */
export const TRADE_MODES: readonly { value: TradeMode; label: string; hint: string }[] = [
  {
    value: 'card',
    label: 'By card',
    hint: 'Any printing and either finish of a card counts as a match.',
  },
  {
    value: 'printing',
    label: 'Exact printing',
    hint: 'Only the exact printing, in the exact finish, counts as a match.',
  },
]

// The handle grammar the API resolves (`auth/username.rs`): a 3–20 character username of
// letters, digits and single inner underscores, then `-` and a zero-padded 4-digit tag.
const HANDLE_RE = /^[A-Za-z0-9_]{3,20}-\d{4}$/
// A public-profile link's handle segment: `…/u/{handle}` followed by anything (a game, a
// wish list, a deck) or nothing.
const PROFILE_PATH_RE = /(?:^|\/)u\/([^/?#]+)/

/** The handle in what was typed or pasted — a bare `alice-0001`, an `@alice-0001`, or a
 * public-profile/collection/wish-list link (`https://…/u/alice-0001/mtg`) — or `null` when
 * there is none. Mirrors the API's canonical form (a 4-digit tag, `0000` refused), so a typo
 * is caught here instead of spending an Analytics-class read on a certain 404. */
export function parseTradeHandle(input: string): string | null {
  let raw = input.trim()
  const fromPath = PROFILE_PATH_RE.exec(raw)
  if (fromPath?.[1]) {
    try {
      raw = decodeURIComponent(fromPath[1])
    } catch {
      return null
    }
  }
  raw = raw.replace(/^@/, '')
  if (!HANDLE_RE.test(raw)) return null
  const [username = '', tag = ''] = splitHandle(raw)
  if (username.startsWith('_') || username.endsWith('_') || username.includes('__')) return null
  if (tag === '0000') return null
  return raw
}

function splitHandle(handle: string): [string, string] {
  const at = handle.lastIndexOf('-')
  return [handle.slice(0, at), handle.slice(at + 1)]
}

/** The display name in a handle (`alice-0001` → `alice`). */
export function handleName(handle: string): string {
  return handle.replace(/-\d{4}$/, '')
}

/** The mode a route query names (`?mode=printing`); anything else is the default. */
export function parseTradeMode(query: LocationQuery): TradeMode {
  const raw = Array.isArray(query.mode) ? query.mode[0] : query.mode
  return raw === 'printing' ? 'printing' : 'card'
}

/** The page's path: `/wishlist/{game}/trade`, with the friend's handle as its last segment
 * once one is picked. */
export function tradePath(game: string, handle?: string | null): string {
  const base = `/wishlist/${encodeURIComponent(game)}/trade`
  return handle ? `${base}/${encodeURIComponent(handle)}` : base
}

/** How a failed read is explained: `not_found` — no public collection for that handle (an
 * unknown handle and a private collection are the API's one 404, so we can't say which);
 * `self` — the caller's own handle (422); `failed` — anything else, worth a retry. */
export type TradeErrorKind = 'not_found' | 'self' | 'failed'

export function tradeErrorKind(status: number | undefined): TradeErrorKind {
  if (status === 404) return 'not_found'
  if (status === 422) return 'self'
  return 'failed'
}

function plural(n: number, noun: string, many = `${noun}s`): string {
  return `${n.toLocaleString()} ${n === 1 ? noun : many}`
}

/** One side's size and value: "5 copies · $12.34 · 2 copies unpriced". The value is the
 * priced copies' sum, so with an unpriced clause beside it it reads as a floor; a side with
 * nothing priced names no money at all (never "$0.00"). */
export function tradeSideLine(totals: TradeSideTotals, formatUsd: FormatUsd): string {
  const parts = [plural(totals.copies, 'copy', 'copies')]
  const value = formatUsd(totals.value_usd)
  if (value) parts.push(totals.unpriced_copies > 0 ? `at least ${value}` : value)
  if (totals.unpriced_copies > 0)
    parts.push(`${plural(totals.unpriced_copies, 'copy', 'copies')} unpriced`)
  return parts.join(' · ')
}

/** The truncated list's note, or `null` when the whole list is shown. */
export function tradeTruncatedNote(totals: TradeSideTotals, shown: number): string | null {
  if (!totals.truncated) return null
  return `Showing the first ${shown.toLocaleString()} of ${plural(totals.lines, 'line')} — the totals cover them all.`
}

/** How the suggestion's balance reads: a tone for its chip, a title and one line of detail. */
export interface TradeVerdict {
  tone: 'success' | 'warning'
  title: string
  detail: string
}

export function tradeVerdict(
  suggestion: TradeSuggestion,
  formatUsd: FormatUsd,
  friend: string,
): TradeVerdict {
  const difference = formatUsd(suggestion.difference_usd) ?? `$${suggestion.difference_usd}`
  const tolerance = formatUsd(suggestion.tolerance_usd) ?? `$${suggestion.tolerance_usd}`
  if (suggestion.favours === 'even') {
    return { tone: 'success', title: 'Even trade', detail: 'Both sides come to the same value.' }
  }
  const side = suggestion.favours === 'you' ? 'your favour' : `${friend}’s favour`
  if (suggestion.balanced) {
    return {
      tone: 'success',
      title: 'Balanced',
      detail: `${difference} apart in ${side} — within ${tolerance}.`,
    }
  }
  // With a side cut to its most valuable copies, or prices rounded for the search, only what
  // was weighed is known not to balance more closely — not everything on offer.
  const partial =
    suggestion.receive.capped || suggestion.give.capped || suggestion.resolution_cents > 1
  return {
    tone: 'warning',
    title: 'Closest we could find',
    detail: `${difference} apart in ${side} — nothing ${partial ? 'we weighed' : 'on offer'} balances it more closely.`,
  }
}

/** Why there is no suggestion, most specific first. */
export type NoSuggestionReason =
  | 'wishlist_private'
  | 'no_matches'
  | 'nothing_to_receive'
  | 'nothing_to_give'
  | 'both_ways'
  | 'unpriced'

export function noSuggestionReason(matches: TradeMatches): NoSuggestionReason {
  if (!matches.give.available) return 'wishlist_private'
  const receive = matches.receive.totals.lines
  const give = matches.give.totals.lines
  if (receive === 0 && give === 0) return 'no_matches'
  if (receive === 0) return 'nothing_to_receive'
  if (give === 0) return 'nothing_to_give'
  // Cards matching both ways never enter the suggestion, so they can leave a side empty.
  if (matches.both_ways_left_out > 0) return 'both_ways'
  return 'unpriced'
}

/** The empty suggestion panel's explanation. */
export function noSuggestionMessage(reason: NoSuggestionReason, friend: string): string {
  switch (reason) {
    case 'wishlist_private':
      return `${friend}’s wish list isn’t public, so we can’t tell what they’d want in return — only what they have that you want.`
    case 'no_matches':
      return `Nothing matches either way: ${friend} holds nothing on your wish list, and you hold nothing on theirs.`
    case 'nothing_to_receive':
      return `${friend} holds nothing on your wish list, so there’s nothing to balance a trade against.`
    case 'nothing_to_give':
      return `You hold nothing on ${friend}’s wish list, so there’s nothing to offer in return.`
    case 'both_ways':
      return `Set aside what you and ${friend} both want and both hold — swapping it back and forth trades nothing — and one side has nothing priced left to balance.`
    case 'unpriced':
      return 'One side has no priced copies, so we can’t balance a trade on price.'
  }
}

/** The note under a suggestion that left out cards matching both ways, or `null` when none
 * did. A "card" is the mode's own unit: any printing of it by card, one printing in one finish
 * by exact printing. */
export function tradeBothWaysNote(matches: TradeMatches): string | null {
  const n = matches.both_ways_left_out
  if (n <= 0) return null
  const unit = plural(n, matches.mode === 'printing' ? 'printing' : 'card')
  return `${unit} you both want and both hold ${n === 1 ? 'was' : 'were'} left out — swapping ${n === 1 ? 'it' : 'them'} back and forth trades nothing.`
}

/** The note under a pick whose side had more priced copies than the search weighs. */
export function tradeCappedNote(suggestion: TradeSuggestion): string | null {
  const { receive, give } = suggestion
  if (!receive.capped && !give.capped) return null
  const which =
    receive.capped && give.capped ? 'each side' : receive.capped ? 'their side' : 'your side'
  return `Only the 100 most valuable copies on ${which} were weighed — cheaper ones were left out.`
}

/** Which way a match list runs: `receive` — they have, you want; `give` — you have, they
 * want. */
export type TradeDirection = 'receive' | 'give'

/** A full-list row's context line: who holds how many, and how many are wanted. By card, the
 * want is the whole card's — the same figure on each of its printing rows — so it says so
 * instead of reading as this printing's (or as summable across rows). */
export function tradeLineContext(
  line: Pick<TradeLine, 'held' | 'wanted'>,
  direction: TradeDirection,
  friend: string,
  mode: TradeMode,
): string {
  const wanted = mode === 'card' ? `${line.wanted} of any printing` : `${line.wanted}`
  return direction === 'receive'
    ? `${friend} holds ${line.held} · you want ${wanted}`
    : `You hold ${line.held} · ${friend} wants ${wanted}`
}

/** A row's money: the line total and the per-copy price beside it (only when more than one
 * copy changes hands). An unpriced row says so — never "$0.00". */
export function tradeLinePrice(
  line: Pick<TradeLine, 'quantity' | 'unit_usd' | 'total_usd'>,
  formatUsd: FormatUsd,
): { total: string; unit: string | null; priced: boolean } {
  const total = formatUsd(line.total_usd)
  if (!total) return { total: 'Unpriced', unit: null, priced: false }
  const unit = line.quantity > 1 ? formatUsd(line.unit_usd) : null
  return { total, unit: unit ? `${unit} each` : null, priced: true }
}
