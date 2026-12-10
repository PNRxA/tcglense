import type { DeckRole } from '@/lib/api/generated'

// ---------- Group draw odds (issue #763): the conditions a viewer builds ----------
//
// The server computes the odds (`GET …/odds`); this module is the client half of the one
// contract it shares with it — the `conditions` query-string grammar — plus the editor's
// draft shape. The grammar, as `api/src/handlers/decks/analysis/odds/params.rs` parses it:
//
//   <min>[-<max>]:<group>   joined by `;`
//   group = lands | role:<role> | section:<name> | cards:<name>|<name>…
//
// with `;`, `|` and `\` inside a name escaped by a `\`. The count leads so a name — the only
// free text — is the tail and may contain `:` itself.

/** The four kinds of group a condition can count. */
export type OddsGroupKind = 'cards' | 'lands' | 'role' | 'section'

/** One condition as the editor holds it, complete or not. */
export interface OddsConditionDraft {
  /** Stable key for the editor's `v-for`. */
  id: number
  kind: OddsGroupKind
  /** `cards`: the card names (any printing). */
  names: string[]
  /** `role`: which role. */
  role: DeckRole
  /** `section`: the section's name. */
  section: string
  /** At least this many seen. */
  min: number
  /** At most this many, or `null` for no upper bound. */
  max: number | null
}

/** The server's bounds (`odds/params.rs`), restated so the editor can't build a 422. */
export const MAX_ODDS_CONDITIONS = 4
export const MAX_GROUP_NAMES = 20
export const MAX_CONDITION_COUNT = 8

/** The roles, in the order the roles panel reports them, with their labels. Typed as a
 * record so a role added to the generated `DeckRole` fails the type check until it's here. */
const ROLE_LABELS: Record<DeckRole, string> = {
  ramp: 'Ramp',
  card_draw: 'Card draw',
  removal: 'Removal',
  board_wipe: 'Board wipes',
  counterspell: 'Counterspells',
  tutor: 'Tutors',
  recursion: 'Recursion',
  protection: 'Protection',
}

export const ROLE_OPTIONS = (Object.keys(ROLE_LABELS) as DeckRole[]).map((role) => ({
  value: role,
  label: ROLE_LABELS[role],
}))

export const GROUP_KIND_OPTIONS: { value: OddsGroupKind; label: string }[] = [
  { value: 'lands', label: 'Lands' },
  { value: 'role', label: 'Role' },
  { value: 'cards', label: 'Cards' },
  { value: 'section', label: 'Section' },
]

let nextId = 0

/** A fresh condition — "at least one land" is a useful default, and complete as it stands. */
export function newCondition(kind: OddsGroupKind = 'lands'): OddsConditionDraft {
  nextId += 1
  return { id: nextId, kind, names: [], role: 'ramp', section: '', min: 1, max: null }
}

/** Escape a name for the grammar: `\`, `;` and `|` get a leading `\`. */
export function escapeOddsName(name: string): string {
  return name.replace(/[\\;|]/g, (c) => `\\${c}`)
}

/** Whether a draft is one the server will accept — the editor sends only these, so a
 * half-built row (no card picked yet) never turns the whole panel into an error. */
export function isComplete(condition: OddsConditionDraft): boolean {
  const { min, max } = condition
  if (!Number.isInteger(min) || min < 0 || min > MAX_CONDITION_COUNT) return false
  if (max !== null && (!Number.isInteger(max) || max < min || max > MAX_CONDITION_COUNT)) {
    return false
  }
  if (max === null && min === 0) return false
  switch (condition.kind) {
    case 'cards':
      return condition.names.length > 0 && condition.names.length <= MAX_GROUP_NAMES
    case 'section':
      return condition.section.trim() !== ''
    case 'role':
      // A role's count is a floor, so the server refuses an upper bound on it.
      return max === null
    case 'lands':
      return true
  }
}

/** Why a draft isn't complete, for the row's hint — the counts first (they can make any
 * kind incomplete), then what the kind still needs; `null` for a complete draft. */
export function incompleteReason(condition: OddsConditionDraft): string | null {
  if (isComplete(condition)) return null
  const { min, max } = condition
  if (!Number.isInteger(min) || min < 0 || min > MAX_CONDITION_COUNT) {
    return `Give an "at least" from 0 to ${MAX_CONDITION_COUNT}.`
  }
  if (max !== null && (!Number.isInteger(max) || max < min || max > MAX_CONDITION_COUNT)) {
    return `Give an "at most" from ${min} to ${MAX_CONDITION_COUNT}.`
  }
  if (condition.kind === 'role' && max !== null) return 'A role takes no upper bound.'
  if (max === null && min === 0) {
    return condition.kind === 'role' ? 'Give at least 1.' : 'Give at least 1, or an upper bound.'
  }
  if (condition.kind === 'cards' && condition.names.length === 0) return 'Add a card to count.'
  if (condition.kind === 'cards') return `Count at most ${MAX_GROUP_NAMES} cards.`
  return 'Choose a section.'
}

function encodeGroup(condition: OddsConditionDraft): string {
  switch (condition.kind) {
    case 'cards':
      return `cards:${condition.names.map(escapeOddsName).join('|')}`
    case 'section':
      return `section:${escapeOddsName(condition.section.trim())}`
    case 'role':
      return `role:${condition.role}`
    case 'lands':
      return 'lands'
  }
}

/** The `conditions` query value for the complete drafts (at most four), or `''` when none
 * is complete — the caller sends nothing then. */
export function encodeConditions(conditions: OddsConditionDraft[]): string {
  return conditions
    .filter(isComplete)
    .slice(0, MAX_ODDS_CONDITIONS)
    .map((condition) => {
      const count =
        condition.max === null ? `${condition.min}` : `${condition.min}-${condition.max}`
      return `${count}:${encodeGroup(condition)}`
    })
    .join(';')
}

/** A probability as the odds panels print it: one decimal, a whole number without it. */
export function percentLabel(probability: number): string {
  return `${(probability * 100).toFixed(1).replace('.0', '')}%`
}
