// Domain layer for the advanced-search builder: the option lists the panel offers and
// the get/set functions that map each control to the Scryfall tokens the backend parser
// understands (api/src/scryfall/search/). Everything here is pure and string-level — it
// reads/writes a query string via the token helpers in searchQuery.ts — so the panel
// (AdvancedSearchPanel.vue) stays presentation-only and the mapping is unit-testable.
//
// Each control owns a small set of keys and only touches its own tokens, so hand-typed
// free text, quoted phrases, regexes and unrelated filters survive untouched. A numeric
// *range* control (mana value, price) owns its key outright: setting either bound
// rewrites the key's `>=`/`<=` tokens, so an unusual hand-typed form for that same key
// (`mv:even`, `mv=3`) is replaced once the range control is used.

import {
  hasFlag,
  readFilter,
  readFlagValues,
  readRange,
  removeFilter,
  setFlag,
  setRange,
  upsertFilter,
} from './searchQuery'
import { formatLabel } from '@/lib/legality'
import type { TagKind } from '@/lib/api'

// --- Option lists (value is the token value; '' means "Any", i.e. no filter) ---------

/** The five WUBRG colour pips, in canonical order. */
export const COLOR_PIPS = [
  { letter: 'w', label: 'White' },
  { letter: 'u', label: 'Blue' },
  { letter: 'b', label: 'Black' },
  { letter: 'r', label: 'Red' },
  { letter: 'g', label: 'Green' },
] as const

/** How the chosen colours are compared (maps to the `c:`/`c=`/`c<=` operators). */
export type ColorMode = 'including' | 'exactly' | 'atMost'

export const COLOR_MODES: readonly { value: ColorMode; label: string }[] = [
  { value: 'including', label: 'Including' },
  { value: 'exactly', label: 'Exactly' },
  { value: 'atMost', label: 'At most' },
]

export const TYPE_OPTIONS: readonly { value: string; label: string }[] = [
  { value: '', label: 'Any type' },
  { value: 'creature', label: 'Creature' },
  { value: 'instant', label: 'Instant' },
  { value: 'sorcery', label: 'Sorcery' },
  { value: 'artifact', label: 'Artifact' },
  { value: 'enchantment', label: 'Enchantment' },
  { value: 'planeswalker', label: 'Planeswalker' },
  { value: 'land', label: 'Land' },
  { value: 'battle', label: 'Battle' },
]

export const RARITY_OPTIONS: readonly { value: string; label: string }[] = [
  { value: '', label: 'Any' },
  { value: 'common', label: 'Common' },
  { value: 'uncommon', label: 'Uncommon' },
  { value: 'rare', label: 'Rare' },
  { value: 'mythic', label: 'Mythic' },
]

// A deliberately compact subset of lib/legality's MTG_FORMATS (the panel dropdown
// stays short); labels come from the shared table so the two can't drift.
const SEARCH_FORMAT_KEYS = [
  'standard',
  'pioneer',
  'modern',
  'legacy',
  'vintage',
  'pauper',
  'commander',
  'brawl',
  'historic',
  'premodern',
  'oldschool',
] as const

export const FORMAT_OPTIONS: readonly { value: string; label: string }[] = [
  { value: '', label: 'Any format' },
  ...SEARCH_FORMAT_KEYS.map((key) => ({ value: key, label: formatLabel(key) })),
]

/**
 * The `is:` predicates the panel offers as toggles. Each toggle owns only its own
 * `is:<value>` token — other `is:` values (hand-typed `is:mdfc`, …) are left alone.
 */
export const CARD_FLAG_OPTIONS: readonly { value: string; label: string }[] = [
  { value: 'foil', label: 'Foil' },
  { value: 'promo', label: 'Promo' },
  { value: 'reprint', label: 'Reprint' },
  { value: 'fullart', label: 'Full art' },
  { value: 'reserved', label: 'Reserved list' },
]

// --- Key groups each control owns (aliases the backend accepts) ----------------------

const COLOR_KEYS = ['c', 'color', 'colors'] as const
const TYPE_KEYS = ['t', 'type'] as const
const RARITY_KEYS = ['r', 'rarity'] as const
const MV_KEYS = ['mv', 'cmc', 'manavalue'] as const
const FORMAT_KEYS = ['f', 'format', 'legal'] as const
const USD_KEYS = ['usd'] as const
const ORACLE_KEYS = ['o', 'oracle'] as const
const SET_KEYS = ['s', 'set', 'e', 'edition'] as const
const ARTIST_KEYS = ['a', 'artist'] as const
const POW_KEYS = ['pow', 'power'] as const
const TOU_KEYS = ['tou', 'toughness'] as const
const CN_KEYS = ['cn', 'number'] as const
const IS_KEYS = ['is'] as const
const ART_TAG_KEYS = ['art', 'arttag', 'atag'] as const
const ORACLE_TAG_KEYS = ['otag', 'function', 'oracletag'] as const

/** Each Tagger vocabulary's filter keys, canonical (the one the builder writes) first. */
const TAG_KEYS: Record<TagKind, readonly [string, ...string[]]> = {
  art: ART_TAG_KEYS,
  oracle: ORACLE_TAG_KEYS,
}

const WUBRG = ['w', 'u', 'b', 'r', 'g']

/** Keep colour letters in WUBRG order and drop anything that isn't a colour. */
function orderColors(letters: readonly string[]): string[] {
  return WUBRG.filter((c) => letters.includes(c))
}

// --- Colours -------------------------------------------------------------------------

export interface ColorSelection {
  letters: string[]
  colorless: boolean
  mode: ColorMode
}

const EMPTY_COLORS: ColorSelection = { letters: [], colorless: false, mode: 'including' }

/** Read the current colour filter, or an empty selection when none/unrecognised. */
export function getColors(query: string): ColorSelection {
  const token = readFilter(query, COLOR_KEYS)
  if (!token) return { ...EMPTY_COLORS }
  const value = token.value.toLowerCase()
  if (value === 'c' || value === 'colorless') {
    return { letters: [], colorless: true, mode: 'including' }
  }
  // Only reflect a plain colour-letter value (wubrg); leave nicknames, `m`, and colour
  // counts for the user to edit as text rather than misreading them into pips.
  if (!/^[wubrg]+$/.test(value)) return { ...EMPTY_COLORS }
  // Only reflect an operator the pips can round-trip losslessly (`:`/`>=` = including,
  // `=` = exactly, `<=` = at most). `!=`/`<`/`>` mean something the three modes can't
  // express, so leave them as raw text rather than misrepresenting (and, on edit,
  // inverting) the filter.
  let mode: ColorMode
  if (token.op === '=') mode = 'exactly'
  else if (token.op === '<=') mode = 'atMost'
  else if (token.op === ':' || token.op === '>=') mode = 'including'
  else return { ...EMPTY_COLORS }
  return { letters: orderColors([...value]), colorless: false, mode }
}

/** Write a colour selection back into the query (empty selection clears it). */
export function setColors(query: string, selection: ColorSelection): string {
  if (selection.colorless) return upsertFilter(query, COLOR_KEYS, 'c', ':', 'c')
  const letters = orderColors(selection.letters)
  if (!letters.length) return removeFilter(query, COLOR_KEYS)
  const op = selection.mode === 'exactly' ? '=' : selection.mode === 'atMost' ? '<=' : ':'
  return upsertFilter(query, COLOR_KEYS, 'c', op, letters.join(''))
}

// --- Type ----------------------------------------------------------------------------

export function getType(query: string): string {
  const value = readFilter(query, TYPE_KEYS)?.value.toLowerCase() ?? ''
  return TYPE_OPTIONS.some((o) => o.value === value) ? value : ''
}

export function setType(query: string, value: string): string {
  return upsertFilter(query, TYPE_KEYS, 't', ':', value)
}

// --- Rarity --------------------------------------------------------------------------

export interface RaritySelection {
  value: string
  orHigher: boolean
}

export function getRarity(query: string): RaritySelection {
  const token = readFilter(query, RARITY_KEYS)
  const value = token?.value.toLowerCase() ?? ''
  if (!RARITY_OPTIONS.some((o) => o.value === value) || !value)
    return { value: '', orHigher: false }
  return { value, orHigher: token!.op === '>=' }
}

export function setRarity(query: string, selection: RaritySelection): string {
  const op = selection.orHigher ? '>=' : ':'
  return upsertFilter(query, RARITY_KEYS, 'r', op, selection.value)
}

// --- Mana value (range) --------------------------------------------------------------

export interface RangeSelection {
  min: string
  max: string
}

export function getManaValue(query: string): RangeSelection {
  return readRange(query, MV_KEYS)
}

export function setManaValue(query: string, range: RangeSelection): string {
  return setRange(query, MV_KEYS, 'mv', range.min, range.max)
}

// --- Format legality -----------------------------------------------------------------

export function getFormat(query: string): string {
  const value = readFilter(query, FORMAT_KEYS)?.value.toLowerCase() ?? ''
  return FORMAT_OPTIONS.some((o) => o.value === value) ? value : ''
}

export function setFormat(query: string, value: string): string {
  return upsertFilter(query, FORMAT_KEYS, 'f', ':', value)
}

// --- Price (USD, range) --------------------------------------------------------------

export function getUsd(query: string): RangeSelection {
  return readRange(query, USD_KEYS)
}

export function setUsd(query: string, range: RangeSelection): string {
  return setRange(query, USD_KEYS, 'usd', range.min, range.max)
}

// --- Power / toughness (ranges) ------------------------------------------------------

export function getPower(query: string): RangeSelection {
  return readRange(query, POW_KEYS)
}

export function setPower(query: string, range: RangeSelection): string {
  return setRange(query, POW_KEYS, 'pow', range.min, range.max)
}

export function getToughness(query: string): RangeSelection {
  return readRange(query, TOU_KEYS)
}

export function setToughness(query: string, range: RangeSelection): string {
  return setRange(query, TOU_KEYS, 'tou', range.min, range.max)
}

// --- Free-text filters (oracle text, set code, artist) --------------------------------

/** Strip the surrounding quotes of a quoted filter value so the input shows plain text,
 * reading its `\"` / `\\` escapes as the backend lexer does. */
function unquote(value: string): string {
  return value.length >= 2 && value.startsWith('"') && value.endsWith('"')
    ? value.slice(1, -1).replace(/\\(["\\])/g, '$1')
    : value
}

/**
 * Quote a name verbatim for an exact match: always quoted, `\` and `"` escaped the way the
 * search lexer reads them — never dropped, since an exact match must carry every character
 * (the server collapses whitespace itself, so a half-typed trailing space survives the panel's
 * round trip). Whitespace-only clears the filter.
 */
export function quoteExactValue(value: string): string {
  return value.trim() ? `"${value.replace(/["\\]/g, (c) => `\\${c}`)}"` : ''
}

/**
 * Make a typed value safe as a single token: drop quote characters (they'd sever the
 * token) and quote the whole value when it contains whitespace so the tokenizer keeps
 * it intact. A whitespace-only value counts as empty (clears the filter).
 */
function quoteTextValue(value: string): string {
  const clean = value.replace(/"/g, '')
  if (!clean.trim()) return ''
  return /\s/.test(clean) ? `"${clean}"` : clean
}

export function getOracleText(query: string): string {
  return unquote(readFilter(query, ORACLE_KEYS)?.value ?? '')
}

export function setOracleText(query: string, value: string): string {
  return upsertFilter(query, ORACLE_KEYS, 'o', ':', quoteTextValue(value))
}

export function getSetCode(query: string): string {
  return unquote(readFilter(query, SET_KEYS)?.value ?? '')
}

export function setSetCode(query: string, value: string): string {
  return upsertFilter(query, SET_KEYS, 's', ':', quoteTextValue(value))
}

export function getArtist(query: string): string {
  return unquote(readFilter(query, ARTIST_KEYS)?.value ?? '')
}

/**
 * Write the artist filter. `a:` is a substring of the credit; a query already holding the
 * exact form (`a="…"`, one whole credited artist — what the stats pages' links open) keeps
 * `=` when the field is edited, so the panel never quietly widens it to a substring.
 */
export function setArtist(query: string, value: string): string {
  if (readFilter(query, ARTIST_KEYS)?.op === '=') return setExactArtist(query, value)
  return upsertFilter(query, ARTIST_KEYS, 'a', ':', quoteTextValue(value))
}

/**
 * Write `a="<name>"` — the search's exact-artist leaf: the printings whose credit names that
 * artist as a whole (`"Ann Lee"`, `"Ann Lee & Bo"`, `"Bo // Ann Lee"`), never a credit that
 * merely contains the text (`"Joann Lee"`). The artist links (card page, artist leaderboard,
 * set stats) are written through here.
 */
export function setExactArtist(query: string, name: string): string {
  return upsertFilter(query, ARTIST_KEYS, 'a', '=', quoteExactValue(name))
}

// --- Collector number ----------------------------------------------------------------

/**
 * Normalise a typed collector number into a single search token: drop a leading `#`
 * (numbers are often written `#234`), plus any whitespace and quote characters that
 * would sever the token. Letters are kept — `234a` is a valid collector number.
 */
function normalizeCn(value: string): string {
  return value.replace(/[#\s"]/g, '')
}

/**
 * The collector-number filter value, reflected only from a `cn:`/`number:` token (the
 * operator the field writes). A hand-typed range (`cn>=250`) can't be shown as one
 * number, so it's left as raw text — still counted and cleared as builder-owned.
 */
export function getCollectorNumber(query: string): string {
  return unquote(readFilter(query, CN_KEYS, [':'])?.value ?? '')
}

/**
 * Write the collector-number filter with the `:` operator so a bare number (`234`)
 * also matches its single-letter `#XXXz` variants (`234a`, …) server-side, while a
 * number carrying a suffix (`234a`) stays an exact match. An empty value clears it.
 */
export function setCollectorNumber(query: string, value: string): string {
  return upsertFilter(query, CN_KEYS, 'cn', ':', normalizeCn(value))
}

// --- Card flags (`is:` toggles) --------------------------------------------------------

/** Which of the offered `is:` flags are present in the query. */
export function getCardFlags(query: string): string[] {
  return CARD_FLAG_OPTIONS.filter((o) => hasFlag(query, IS_KEYS, o.value)).map((o) => o.value)
}

/** Turn a single `is:` flag on or off, leaving the key's other values untouched. */
export function setCardFlag(query: string, flag: string, on: boolean): string {
  return setFlag(query, IS_KEYS, 'is', flag, on)
}

// --- Tagger tags (`art:` art tags, `otag:` function tags) -----------------------------
//
// Both vocabularies behave identically in the query — multi-valued (like `is:`), each
// tag its own token, several tags narrowing — and differ only in their keys, so every
// helper takes the kind. Reads accept any alias (`art`/`arttag`/`atag`,
// `otag`/`function`/`oracletag`); writes use the canonical key (`art:`, `otag:`).

/** The key the builder writes for the kind's tags (`art` / `otag`). */
export function tagFilterKey(kind: TagKind): string {
  return TAG_KEYS[kind][0]
}

/**
 * Normalise a typed/picked tag into Tagger's slug shape: lowercase, quotes dropped,
 * whitespace runs collapsed to single hyphens (`"Rashida Scalebane"` →
 * `rashida-scalebane`) — the same normalisation the backend applies, so what the chip
 * shows is what the filter matches.
 */
export function tagSlug(value: string): string {
  return unquote(value).replace(/"/g, '').toLowerCase().split(/\s+/).filter(Boolean).join('-')
}

/**
 * The kind's tags currently in the query, as verbatim token values (quotes/casing
 * intact) so [`removeTag`] can round-trip them. Display with [`tagSlug`].
 */
export function getTagValues(query: string, kind: TagKind): string[] {
  return readFlagValues(query, TAG_KEYS[kind])
}

/** Add one tag (slug-normalised) under the kind's canonical key; a tag already present
 * (under any alias or quoting) is left alone rather than duplicated. */
export function addTag(query: string, kind: TagKind, value: string): string {
  const slug = tagSlug(value)
  if (!slug) return query
  if (getTagValues(query, kind).some((v) => tagSlug(v) === slug)) return query
  return setFlag(query, TAG_KEYS[kind], TAG_KEYS[kind][0], slug, true)
}

/** Remove one tag by its verbatim token value, leaving other tags untouched. */
export function removeTag(query: string, kind: TagKind, value: string): string {
  return setFlag(query, TAG_KEYS[kind], TAG_KEYS[kind][0], value, false)
}

/** Toggle a tag: remove it when present (under any alias/quoting), else add it —
 * the tag browser's click behaviour. */
export function toggleTag(query: string, kind: TagKind, value: string): string {
  const slug = tagSlug(value)
  const existing = getTagValues(query, kind).find((v) => tagSlug(v) === slug)
  return existing != null ? removeTag(query, kind, existing) : addTag(query, kind, value)
}

// --- Aggregate helpers ---------------------------------------------------------------

// The key-groups the builder owns — the single source of truth for both the active
// count and Clear, so the two never disagree about what counts as builder-owned.
const BUILDER_KEY_GROUPS = [
  COLOR_KEYS,
  TYPE_KEYS,
  RARITY_KEYS,
  MV_KEYS,
  FORMAT_KEYS,
  USD_KEYS,
  ORACLE_KEYS,
  SET_KEYS,
  ARTIST_KEYS,
  POW_KEYS,
  TOU_KEYS,
  CN_KEYS,
  IS_KEYS,
  ART_TAG_KEYS,
  ORACLE_TAG_KEYS,
] as const

/**
 * How many builder-owned filter groups are present — drives the trigger's count badge and
 * whether Clear is enabled. Counts by token *presence* (not by whether a control can
 * reflect it), so a hand-typed value the pips/selects can't show (`c:golgari`, `c:3`,
 * `r:special`) still counts and can be cleared, matching clearBuilderFilters exactly.
 */
export function activeFilterCount(query: string): number {
  return BUILDER_KEY_GROUPS.filter((keys) => readFilter(query, keys) !== null).length
}

// The groups whose controls the filter fields show up front; the rest sit under "More filters".
const QUICK_KEY_GROUPS: readonly (readonly string[])[] = [
  COLOR_KEYS,
  RARITY_KEYS,
  TYPE_KEYS,
  USD_KEYS,
]

/** How many of the active filter groups live under "More filters", so the closed disclosure
 * can say it holds some. */
export function moreFilterCount(query: string): number {
  return BUILDER_KEY_GROUPS.filter(
    (keys) => !QUICK_KEY_GROUPS.includes(keys) && readFilter(query, keys) !== null,
  ).length
}

/** Strip every builder-owned filter, leaving free text and unrelated tokens intact. */
export function clearBuilderFilters(query: string): string {
  let next = query
  for (const keys of BUILDER_KEY_GROUPS) {
    next = removeFilter(next, keys)
  }
  return next
}
