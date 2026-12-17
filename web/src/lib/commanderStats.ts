// The commander landscape page's pure helpers: the page path, how a colour identity is named
// and spelled as mana pips, how the 32 identities group for display, and the small folds the
// charts draw (cumulative growth, the all-identities per-year total, a share of the largest).
// Nothing here fetches or touches Vue.

import type { CommanderIdentity } from '@/lib/api'
import { colorLettersToText } from '@/lib/mana'
import { statsPagePath } from '@/lib/statsPages'

/** The page's path for a game — the canonical URL (the page has no view state). */
export function commanderStatsPath(game: string): string {
  return statsPagePath(game, 'commander')
}

/** A stable key for an identity: its WUBRG letters joined, `C` for colourless. */
export function identityKey(letters: readonly string[]): string {
  return letters.length ? letters.join('') : 'C'
}

// The community's names for every colour combination: guilds (two), shards and wedges
// (three), Nephilim (four, named for the colour each lacks).
const IDENTITY_NAMES: Readonly<Record<string, string>> = {
  C: 'Colourless',
  W: 'White',
  U: 'Blue',
  B: 'Black',
  R: 'Red',
  G: 'Green',
  WU: 'Azorius',
  WB: 'Orzhov',
  WR: 'Boros',
  WG: 'Selesnya',
  UB: 'Dimir',
  UR: 'Izzet',
  UG: 'Simic',
  BR: 'Rakdos',
  BG: 'Golgari',
  RG: 'Gruul',
  WUB: 'Esper',
  WUR: 'Jeskai',
  WUG: 'Bant',
  WBR: 'Mardu',
  WBG: 'Abzan',
  WRG: 'Naya',
  UBR: 'Grixis',
  UBG: 'Sultai',
  URG: 'Temur',
  BRG: 'Jund',
  WUBR: 'Yore-Tiller',
  WUBG: 'Witch-Maw',
  WURG: 'Ink-Treader',
  WBRG: 'Dune-Brood',
  UBRG: 'Glint-Eye',
  WUBRG: 'Five-colour',
}

/** "Azorius" for `['W', 'U']`; the letters themselves for anything unnamed. */
export function identityName(letters: readonly string[]): string {
  const key = identityKey(letters)
  return IDENTITY_NAMES[key] ?? key
}

/** The identity as `{W}{U}` pip text for `ManaSymbols`; `{C}` for colourless. */
export function identityPips(letters: readonly string[]): string {
  return letters.length ? colorLettersToText(letters) : '{C}'
}

const COLOUR_WORDS: Readonly<Record<string, string>> = {
  W: 'white',
  U: 'blue',
  B: 'black',
  R: 'red',
  G: 'green',
}

/** "Azorius (white, blue)" — the accessible label a row of pips stands for. */
export function identityLabel(letters: readonly string[]): string {
  const name = identityName(letters)
  if (!letters.length) return name
  if (letters.length === 1) return name
  return `${name} (${letters.map((l) => COLOUR_WORDS[l] ?? l).join(', ')})`
}

/** The display groups the 32 identities fall into, by colour count. */
export const IDENTITY_GROUPS: readonly { colours: readonly number[]; label: string }[] = [
  { colours: [0, 1], label: 'Colourless & mono-coloured' },
  { colours: [2], label: 'Two colours' },
  { colours: [3], label: 'Three colours' },
  { colours: [4, 5], label: 'Four & five colours' },
]

/** Split rows carrying an `identity` into [`IDENTITY_GROUPS`], keeping the server's order
 * within each group and dropping a group with no rows. */
export function groupByColours<T extends { identity: readonly string[] }>(
  rows: readonly T[],
): { label: string; rows: T[] }[] {
  return IDENTITY_GROUPS.map((group) => ({
    label: group.label,
    rows: rows.filter((row) => group.colours.includes(row.identity.length)),
  })).filter((group) => group.rows.length > 0)
}

/** Running totals: `[1, 0, 2]` → `[1, 1, 3]`. */
export function cumulative(counts: readonly number[]): number[] {
  let total = 0
  return counts.map((count) => (total += count))
}

/** New commanders per year across every identity (aligned with the response's `years`). */
export function totalByYear(identities: readonly CommanderIdentity[], years: number): number[] {
  const totals: number[] = Array.from({ length: years }, () => 0)
  for (const identity of identities) {
    identity.by_year.forEach((count, i) => {
      if (i < years) totals[i] = (totals[i] ?? 0) + count
    })
  }
  return totals
}

/** `count` as a share of `max`, as a CSS percentage (0% for an empty scale). */
export function shareOf(count: number, max: number): string {
  return max > 0 ? `${(count / max) * 100}%` : '0%'
}

// Commander Spellbook's bracket tags this app can name (the combo panels' own wording);
// any other tag shows as its code, since upstream may add tags.
const BRACKET_TAGS: Readonly<Record<string, string>> = {
  C: 'Casual',
  R: 'Ruthless',
}

/** "Casual (C)", "S" for a tag we can't name, "Untagged" for none. */
export function bracketTagLabel(tag: string | null): string {
  if (tag == null) return 'Untagged'
  const name = BRACKET_TAGS[tag]
  return name ? `${name} (${tag})` : tag
}

/** `#1,204` — an EDHREC rank as the lists print it. */
export function rankLabel(rank: number): string {
  return `#${rank.toLocaleString('en-US')}`
}

/** "1 commander" / "3 commanders". */
export function plural(count: number, one: string, many = `${one}s`): string {
  return `${count.toLocaleString('en-US')} ${count === 1 ? one : many}`
}

/** "is" for one, "are" for any other count — the verb that follows a counted noun. */
function isAre(count: number): string {
  return count === 1 ? 'is' : 'are'
}

/** An identity's banned note: "Also 1 card that could lead but is banned in Commander". */
export function bannedNote(count: number): string {
  const that = count === 1 ? 'card that could lead but' : 'cards that could lead but'
  return `Also ${count.toLocaleString('en-US')} ${that} ${isAre(count)} banned in Commander`
}

/** "1 commander with no known printing date isn't charted." / "… 3 commanders … aren't …". */
export function undatedNote(count: number): string {
  const negated = count === 1 ? "isn't" : "aren't"
  return `${plural(count, 'commander')} with no known printing date ${negated} charted.`
}
