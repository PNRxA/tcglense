import type { Card, CustomSlipLimits, CustomSlipRequest, HelperSlipInfo } from '@/lib/api'
import { quoteExactValue } from '@/lib/searchBuilder'

// The custom token slip's form rules — pure, so they're unit-tested apart from the dialog. The
// server cleans and bounds every field again (`api/src/printers/slips.rs`) and answers a 422
// the dialog shows; these mirror its rules only so the form can say what's wrong while the
// user types and never spends a preview on a token it already knows is refused.

/** What the custom token form edits. Two quick starts share the one wire shape (`custom`). */
export type SlipDraftMode = 'pt' | 'copy'

/** The catalog card whose art the token prints, with what the form shows of it. */
export interface SlipArtChoice {
  game: string
  cardId: string
  name: string
  setCode: string
  setName: string
  collectorNumber: string
}

export interface SlipDraft {
  mode: SlipDraftMode
  /** The token's name ("Beast"), in the P/T mode. */
  name: string
  /** The copied card's name ("Sol Ring"), in the copy mode: the name prints as "Copy of …". */
  copyOf: string
  typeLine: string
  power: string
  toughness: string
  text: string
  /** Null: text only. */
  art: SlipArtChoice | null
}

/** The copy quick start's name prefix. */
export const COPY_PREFIX = 'Copy of '

/** The copy quick start's suggested type line. */
export const COPY_TYPE_LINE = 'Token'

/** The server's limits, for before the catalog has loaded (it always sends its own). */
export const DEFAULT_SLIP_LIMITS: CustomSlipLimits = {
  name_max: 60,
  type_line_max: 60,
  text_max: 500,
  pt_max: 4,
}

export function emptySlipDraft(mode: SlipDraftMode = 'pt'): SlipDraft {
  return {
    mode,
    name: '',
    copyOf: '',
    typeLine: mode === 'copy' ? COPY_TYPE_LINE : '',
    power: '',
    toughness: '',
    text: '',
    art: null,
  }
}

/** A search hit as the form's art choice. */
export function slipArtFromCard(game: string, card: Card): SlipArtChoice {
  return {
    game,
    cardId: card.id,
    name: card.name,
    setCode: card.set_code,
    setName: card.set_name,
    collectorNumber: card.collector_number,
  }
}

/** The printing an art choice comes from: `M11 #174 · Magic 2011` (the code first, so a cut
 *  line loses the set's name). */
export function slipArtPrinting(art: SlipArtChoice): string {
  return `${art.setCode.toUpperCase()} #${art.collectorNumber} · ${art.setName}`
}

// What the art search takes for search syntax rather than a card's name, one whitespace-separated
// word at a time: a filter (`t:beast`, `-pow>=3`, `(art:squirrel`), `!exact`, `-word` or
// `/regex/`. A name's own punctuation is none of these: "Circle of Protection: Red" has nothing
// against its colon, and "Who // What" is no regex.
const SEARCH_WORD = /^[-(]*(?:[a-z]+(?::|=|!=|[<>]=?)[^\s)]|!\S|\/[^/])|^\(*-\S/i

function isSearchSyntax(term: string): boolean {
  return term.split(/\s+/).some((word) => SEARCH_WORD.test(word))
}

/** The apostrophes and quotes a phone's keyboard types, as card names spell them. */
function plainQuotes(term: string): string {
  return term
    .trim()
    .replace(/[‘’]/g, "'")
    .replace(/[“”]/g, '"')
}

/** The words of a name, each to be found somewhere in it: `"a phrase"` is one, and a lone quote
 *  is a character like any other. */
function nameWords(name: string): string[] {
  const paired = (name.split('"').length - 1) % 2 === 0
  return paired
    ? [...name.matchAll(/"([^"]*)"|[^\s"]+/g)].map((match) => match[1] ?? match[0])
    : name.split(/\s+/)
}

/** The card search behind the art picker: one hit per artwork. A name goes out with every word
 *  quoted, so no punctuation (or "or") in it is read as search syntax; a term that is a search
 *  is sent as typed, grouped so an `or` stays inside it. */
export function slipArtQuery(term: string): string {
  const typed = plainQuotes(term)
  if (isSearchSyntax(typed)) return `(${typed}) unique:art`
  return [...nameWords(typed).map(quoteExactValue).filter(Boolean), 'unique:art'].join(' ')
}

/** The same for cards named exactly the term, listed first (a search for "Beast" is mostly for
 *  the Beast, not Akroma's Beast). Null when the term is a search rather than a name. */
export function slipArtExactQuery(term: string): string | null {
  const name = plainQuotes(term)
  return !name || isSearchSyntax(name) ? null : `!${quoteExactValue(name)} unique:art`
}

/**
 * Switch a draft's quick start, keeping what was typed: the copy mode suggests the `Token`
 * type line when there is none, and the P/T mode drops that suggestion again if untouched. The
 * chosen art stays.
 */
export function switchSlipMode(draft: SlipDraft, mode: SlipDraftMode): SlipDraft {
  if (draft.mode === mode) return draft
  const typeLine = draft.typeLine.trim()
  if (mode === 'copy' && typeLine === '') return { ...draft, mode, typeLine: COPY_TYPE_LINE }
  if (mode === 'pt' && typeLine === COPY_TYPE_LINE) return { ...draft, mode, typeLine: '' }
  return { ...draft, mode }
}

/** Characters the copy mode's "Copy of" field may hold (the whole name is bounded). */
export function copyOfMax(limits: CustomSlipLimits): number {
  return Math.max(1, limits.name_max - COPY_PREFIX.length)
}

// What the server drops before judging a field (`text::is_stripped_from_display`): every
// control character (Unicode Cc) and the bidi controls. Before that, every whitespace
// character (Unicode White_Space, as Rust's `char::is_whitespace` — a tab, a no-break space,
// …) becomes a space, and runs of spaces collapse to one. Spelled out rather than `\s`, which
// also matches U+FEFF.
const WHITESPACE = /[\t\n\v\f\r \u0085\u00a0\u1680\u2000-\u200a\u2028\u2029\u202f\u205f\u3000]/
const WHITESPACE_ALL = new RegExp(WHITESPACE.source, 'g')
// Matching control characters is the point here.
// oxlint-disable-next-line no-control-regex
const STRIPPED = /[\u0000-\u001f\u007f-\u009f\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069]/g

/** Drop every control and bidi-control character (what the server never prints). */
export function stripDisplay(value: string): string {
  return value.replace(STRIPPED, '')
}

/** One line as the server keeps it (`clean_line`): whitespace as single spaces, control and
 *  bidi characters dropped, the ends trimmed. */
export function cleanLine(value: string): string {
  return stripDisplay(value.replace(WHITESPACE_ALL, ' ')).split(' ').filter(Boolean).join(' ')
}

/** Rules text as the server keeps it: one paragraph per line (`\r\n` and `\r` are one
 *  newline), each line cleaned, blank lines dropped. */
export function cleanText(text: string): string {
  return text.replace(/\r\n?/g, '\n').split('\n').map(cleanLine).filter(Boolean).join('\n')
}

/** Characters as the server counts them (code points, not UTF-16 units). */
export function charCount(value: string): number {
  return [...value].length
}

/** The longest body a `{…}` symbol may have (`{T}`, `{2/W}`, `{W/U/P}`). */
export const SYMBOL_MAX = 5

/** Whether every `{…}` in the text is a plausible symbol: a body of 1–5 characters with no
 *  whitespace (the server refuses anything else — it would be clipped on paper). */
export function hasOnlyShortSymbols(text: string): boolean {
  for (const match of text.matchAll(/\{([^{}]*)\}/g)) {
    const body = match[1] ?? ''
    if (!body || charCount(body) > SYMBOL_MAX || WHITESPACE.test(body)) return false
  }
  return true
}

/** The name the slip prints: the typed name, or "Copy of <card>" in the copy mode. */
export function slipDraftName(draft: SlipDraft): string {
  if (draft.mode === 'copy') {
    const card = cleanLine(draft.copyOf)
    return card ? `${COPY_PREFIX}${card}` : ''
  }
  return cleanLine(draft.name)
}

/** Power or toughness as sent: stripped and trimmed (whitespace inside is refused first). */
function cleanStat(value: string): string {
  return stripDisplay(value.trim()).trim()
}

/** What's wrong with a draft, per field (absent = fine). */
export interface SlipDraftIssues {
  /** No name yet — not an error to shout about, the preview just waits for one. */
  name?: string
  typeLine?: string
  pt?: string
  text?: string
}

/** Mirror the server's custom-token rules on the cleaned fields: a name, lengths in
 *  characters, P/T both or neither without whitespace, and short `{…}` symbols. (One server
 *  rule can't be mirrored — a character the printer's font can't draw — so its 422 is shown
 *  in place of the preview.) */
export function slipDraftIssues(draft: SlipDraft, limits: CustomSlipLimits): SlipDraftIssues {
  const issues: SlipDraftIssues = {}
  const name = slipDraftName(draft)
  if (!name) {
    issues.name =
      draft.mode === 'copy' ? 'Enter the card this token copies.' : 'Give the token a name.'
  } else if (charCount(name) > limits.name_max) {
    issues.name = `The name can be at most ${limits.name_max} characters.`
  }
  if (charCount(cleanLine(draft.typeLine)) > limits.type_line_max) {
    issues.typeLine = `The type line can be at most ${limits.type_line_max} characters.`
  }
  // Whitespace is judged on the raw input (a tab inside "1\t2" is refused, never collapsed).
  if (WHITESPACE.test(draft.power.trim()) || WHITESPACE.test(draft.toughness.trim())) {
    issues.pt = 'Power and toughness can’t contain spaces.'
  } else {
    const power = cleanStat(draft.power)
    const toughness = cleanStat(draft.toughness)
    if (Boolean(power) !== Boolean(toughness)) {
      issues.pt = power
        ? 'Add a toughness too, or clear the power.'
        : 'Add a power too, or clear the toughness.'
    } else if (charCount(power) > limits.pt_max || charCount(toughness) > limits.pt_max) {
      issues.pt = `Power and toughness can be at most ${limits.pt_max} characters each.`
    }
  }
  const text = cleanText(draft.text)
  if (charCount(text) > limits.text_max) {
    issues.text = `The rules text can be at most ${limits.text_max} characters.`
  } else if (!hasOnlyShortSymbols(text)) {
    issues.text = 'Symbols in braces are short, like {T} or {2/W}.'
  }
  return issues
}

/** Whether the issues leave the draft printable. */
export function isSlipDraftValid(issues: SlipDraftIssues): boolean {
  return Object.keys(issues).length === 0
}

/** The draft as the wire's `custom` token — trimmed, blank optionals omitted — or null while
 *  it is invalid (so no preview or print is ever asked for it). */
export function customSlipFromDraft(
  draft: SlipDraft,
  limits: CustomSlipLimits,
): CustomSlipRequest | null {
  if (!isSlipDraftValid(slipDraftIssues(draft, limits))) return null
  const slip: CustomSlipRequest = { name: slipDraftName(draft) }
  const typeLine = cleanLine(draft.typeLine)
  if (typeLine) slip.type_line = typeLine
  const text = cleanText(draft.text)
  if (text) slip.text = text
  const power = cleanStat(draft.power)
  const toughness = cleanStat(draft.toughness)
  if (power && toughness) {
    slip.power = power
    slip.toughness = toughness
  }
  if (draft.art) slip.art = { game: draft.art.game, card_id: draft.art.cardId }
  return slip
}

/** What a slip dialog is opened for: one helper, or the custom token form. */
export type SlipChoice = { kind: 'helper'; helper: HelperSlipInfo } | { kind: 'custom' }
