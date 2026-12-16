import { formatAverage, humanise } from '@/lib/almanac'

// The records page's wording: each record's title and blurb, why one is unavailable, and a
// value in its unit.

// ---------- Records ----------

const RECORD_COPY: Record<string, { title: string; blurb: string }> = {
  longest_name: { title: 'Longest name', blurb: 'The most characters in a card name.' },
  shortest_name: { title: 'Shortest name', blurb: 'The fewest characters in a card name.' },
  longest_rules_text: {
    title: 'Longest rules text',
    blurb: 'The most characters of rules text, every face and reminder text included.',
  },
  highest_mana_value: { title: 'Highest mana value', blurb: 'The most expensive cards to cast.' },
  most_colored_pips: {
    title: 'Most coloured pips',
    blurb: 'The most coloured mana symbols in a mana cost.',
  },
  biggest_power: { title: 'Biggest power', blurb: 'The hardest-hitting creatures.' },
  biggest_toughness: { title: 'Biggest toughness', blurb: 'The sturdiest creatures.' },
  most_keywords: { title: 'Most keywords', blurb: 'The most keyword abilities on one card.' },
  most_printings: { title: 'Most printings', blurb: 'The cards reprinted the most times.' },
  most_rulings: { title: 'Most rulings', blurb: 'The cards with the most official rulings.' },
  oldest_never_reprinted: {
    title: 'Oldest never reprinted',
    blurb: 'The earliest cards that have only ever had one printing.',
  },
}

/** A record's title and blurb; a key the page doesn't know yet reads as its humanised self. */
export function recordCopy(key: string): { title: string; blurb: string } {
  return RECORD_COPY[key] ?? { title: humanise(key), blurb: '' }
}

/** Why a record has no holders on this server — the honest absence, never a row of zeros. */
export function unavailableRecordNote(key: string): string {
  if (key === 'most_rulings') return "rulings haven't been imported on this server yet."
  return 'the catalog has nothing to rank for it yet.'
}

const UNIT_NOUNS: Record<string, [string, string]> = {
  characters: ['character', 'characters'],
  mana_value: ['mana value', 'mana value'],
  pips: ['pip', 'pips'],
  power: ['power', 'power'],
  toughness: ['toughness', 'toughness'],
  keywords: ['keyword', 'keywords'],
  printings: ['printing', 'printings'],
  rulings: ['ruling', 'rulings'],
}

/** A record value split for display: the figure, and the unit word under it (`43` +
 * `characters`, `16` + `mana value`, `1993-08-05` + `first printed`). */
export function recordValueParts(
  unit: string,
  value: number,
  detail: string | null,
): { figure: string; unit: string } {
  if (unit === 'year') return { figure: detail ?? String(value), unit: 'first printed' }
  const figure = formatAverage(value)
  const nouns = UNIT_NOUNS[unit]
  const word = nouns ? (value === 1 ? nouns[0] : nouns[1]) : humanise(unit).toLowerCase()
  return { figure, unit: detail ? `${word} (${detail})` : word }
}

/** A record value in one line (`43 characters`) — the accessible wording of the same parts. */
export function formatRecordValue(unit: string, value: number, detail: string | null): string {
  const parts = recordValueParts(unit, value, detail)
  return `${parts.figure} ${parts.unit}`
}
