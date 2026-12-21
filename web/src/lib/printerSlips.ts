import type { CustomSlipLimits, CustomSlipRequest, HelperSlipInfo } from '@/lib/api'

// The custom token slip's form rules — pure, so they're unit-tested apart from the dialog. The
// server cleans and bounds every field again (`api/src/printers/slips.rs`) and answers a 422
// the dialog shows; these mirror its rules only so the form can say what's wrong while the
// user types and never spends a preview on a token it already knows is refused.

/** What the custom token form edits. Two quick starts share the one wire shape (`custom`). */
export type SlipDraftMode = 'pt' | 'copy'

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
  }
}

/**
 * Switch a draft's quick start, keeping what was typed: the copy mode suggests the `Token`
 * type line when there is none, and the P/T mode drops that suggestion again if untouched.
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

/** The name the slip prints: the typed name, or "Copy of <card>" in the copy mode. */
export function slipDraftName(draft: SlipDraft): string {
  if (draft.mode === 'copy') {
    const card = draft.copyOf.trim()
    return card ? `${COPY_PREFIX}${card}` : ''
  }
  return draft.name.trim()
}

/** Rules text as the server keeps it: each line trimmed, blank lines dropped. */
function cleanText(text: string): string {
  return text
    .replace(/\r\n?/g, '\n')
    .split('\n')
    .map((line) => line.trim())
    .filter(Boolean)
    .join('\n')
}

/** What's wrong with a draft, per field (absent = fine). */
export interface SlipDraftIssues {
  /** No name yet — not an error to shout about, the preview just waits for one. */
  name?: string
  typeLine?: string
  pt?: string
  text?: string
}

/** Mirror the server's custom-token rules (name required, lengths, P/T both-or-neither and
 *  no spaces). Lengths count characters (code points), as the server does. */
export function slipDraftIssues(draft: SlipDraft, limits: CustomSlipLimits): SlipDraftIssues {
  const issues: SlipDraftIssues = {}
  const length = (value: string) => [...value].length
  const name = slipDraftName(draft)
  if (!name) {
    issues.name =
      draft.mode === 'copy' ? 'Enter the card this token copies.' : 'Give the token a name.'
  } else if (length(name) > limits.name_max) {
    issues.name = `The name can be at most ${limits.name_max} characters.`
  }
  if (length(draft.typeLine.trim()) > limits.type_line_max) {
    issues.typeLine = `The type line can be at most ${limits.type_line_max} characters.`
  }
  const power = draft.power.trim()
  const toughness = draft.toughness.trim()
  if (/\s/.test(power) || /\s/.test(toughness)) {
    issues.pt = 'Power and toughness can’t contain spaces.'
  } else if (Boolean(power) !== Boolean(toughness)) {
    issues.pt = power
      ? 'Add a toughness too, or clear the power.'
      : 'Add a power too, or clear the toughness.'
  } else if (length(power) > limits.pt_max || length(toughness) > limits.pt_max) {
    issues.pt = `Power and toughness can be at most ${limits.pt_max} characters each.`
  }
  if (length(cleanText(draft.text)) > limits.text_max) {
    issues.text = `The rules text can be at most ${limits.text_max} characters.`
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
  const typeLine = draft.typeLine.trim()
  if (typeLine) slip.type_line = typeLine
  const text = cleanText(draft.text)
  if (text) slip.text = text
  const power = draft.power.trim()
  const toughness = draft.toughness.trim()
  if (power && toughness) {
    slip.power = power
    slip.toughness = toughness
  }
  return slip
}

/** What a slip dialog is opened for: one helper, or the custom token form. */
export type SlipChoice = { kind: 'helper'; helper: HelperSlipInfo } | { kind: 'custom' }
