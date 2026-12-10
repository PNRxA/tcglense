import type { RuleKind, RuleRef, RulesSource } from '@/lib/api'
import { stripManaBraces } from '@/lib/mana'
import { parseReleaseDate } from '@/lib/releaseDate'
import type { Crumb } from '@/lib/structuredData'

// The Comprehensive Rules pages' pure half (issue #761): where they live, how an entry is
// named in a heading, a breadcrumb or a page title, and the attribution line. The text itself
// is the API's (vendored, Wizards of the Coast's); nothing here rewrites it. Cross-reference
// links inside the text are `lib/rulesText.ts`.

/** The all-games hub. */
export const RULES_HUB_PATH = '/rules'

/** Where a game's rules live — the contents and the search. Game-scoped like the rest of the
 * catalog, so a second game's rulebook needs no new route shape. The sitemap builds the same
 * paths in `api/src/handlers/sitemap.rs`. */
export function rulesPath(game: string): string {
  return `/rules/${encodeURIComponent(game)}`
}

/** One entry's page: a section (`7`), a rule (`702`), a subrule (`702.19`) or a lettered
 * subrule (`702.19b`). Rule numbers are URL-safe as they stand. */
export function rulePath(game: string, number: string): string {
  return `${rulesPath(game)}/${number}`
}

/** What an entry is called in prose, by its level. A glossary term has no number. */
export const RULE_KIND_LABELS: Readonly<Record<RuleKind, string>> = {
  section: 'Section',
  rule: 'Rule',
  subrule: 'Rule',
  sub_subrule: 'Rule',
  glossary: 'Glossary',
}

/** The fields every entry shape (`RuleRef`, `RuleEntry`, `RuleHit` with a number) shares. */
type Titled = Pick<RuleRef, 'number' | 'text' | 'heading'>

/** Clip `text` to `max` characters at a word boundary, with an ellipsis. */
export function clipText(text: string, max: number): string {
  const flat = text.replace(/\s+/g, ' ').trim()
  if (flat.length <= max) return flat
  const clipped = flat.slice(0, max - 1)
  const lastSpace = clipped.lastIndexOf(' ')
  return `${(lastSpace > 0 ? clipped.slice(0, lastSpace) : clipped).replace(/[,;:.]$/, '')}…`
}

/** A short name for an entry: a heading's own title (`Trample`), else the start of its
 * sentence — for a breadcrumb, a previous/next link or a page title. */
export function ruleShortText(entry: Titled, max = 48): string {
  return entry.heading ? entry.text : clipText(entry.text, max)
}

/** `702.19 Trample` — an entry's number with its short name. */
export function ruleLabel(entry: Titled, max = 48): string {
  return `${entry.number} ${ruleShortText(entry, max)}`
}

/** Home › Rules › {ancestors…} › {entry} — the visible trail and the JSON-LD
 * `BreadcrumbList`. The Rules crumb is the game's contents (where "all rules" means
 * something), each ancestor links to its own page, and the terminal crumb is the entry. */
export function ruleCrumbs(game: string, ancestors: RuleRef[], entry: Titled): Crumb[] {
  return [
    { label: 'Home', to: '/' },
    { label: 'Rules', to: rulesPath(game) },
    ...ancestors.map((ancestor) => ({
      label: ruleLabel(ancestor, 32),
      to: rulePath(game, ancestor.number),
    })),
    { label: ruleLabel(entry, 32) },
  ]
}

/** The longest meta description we emit — the same budget `lib/structuredData.ts` uses. */
const MAX_DESCRIPTION = 160

/** The SERP snippet for an entry's page: the rule text itself leads (that is the answer), a
 * heading reads as "… Comprehensive Rules 702.19, Trample." plus its first child, and the whole is clipped at a word
 * boundary. Mana braces are stripped — a literal `{T}` in a search result reads as a bug. */
export function ruleMetaDescription(
  entry: Titled,
  source: RulesSource,
  firstChild?: Titled,
): string {
  const body = entry.heading
    ? `${source.name} ${entry.number}, ${entry.text}.` +
      (firstChild ? ` ${firstChild.number} ${firstChild.text}` : '')
    : `${entry.number} ${entry.text}`
  return clipText(stripManaBraces(body), MAX_DESCRIPTION)
}

/** `November 6, 2026` from the wire's ISO date — parsed as a local date so it never shows a
 * day early west of UTC. Falls back to the raw string if it doesn't parse. */
export function formatEffectiveDate(iso: string): string {
  const date = parseReleaseDate(iso)
  if (!date) return iso
  return date.toLocaleDateString(undefined, { year: 'numeric', month: 'long', day: 'numeric' })
}

/** The attribution a page carries: the document's name, its effective date and publisher. */
export function rulesAttribution(source: RulesSource, effectiveDate: string): string {
  return `${source.name}, effective ${formatEffectiveDate(effectiveDate)} · © ${source.publisher}`
}
