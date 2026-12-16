// The set/product import's form → request mapping and its plan wording, pure. The server
// decides everything (what is placed, reserved, added, whether it fits — `docs/api-contracts.md`
// § Binders); this only builds the spec the form describes and words the dry run's answer.
//
// Sealed wording (`docs/invariants.md` § Sealed products): a product's entries are the cards it
// *guarantees* — one per distinct card, never a count of the copies in the box — so a product's
// total is always worded "guaranteed cards", the label `lib/productCounts.ts` uses.

import type {
  BinderImportFill,
  BinderImportOrder,
  BinderImportPlan,
  BinderImportSpec,
  BinderImportStart,
} from '@/lib/api'
import { pageOf } from '@/lib/binderPages'

export type BinderImportKind = 'set' | 'product'

/** What the import form holds. The chosen set/product keeps its name for the picker's chip. */
export interface BinderImportForm {
  kind: BinderImportKind
  setCode: string
  setName: string
  productId: string
  productName: string
  order: BinderImportOrder
  /** Linked binders only — a standalone binder always takes the whole list. */
  fill: BinderImportFill
  /** Linked + `owned` only: with every entry placed there is nothing to leave a gap for. */
  leaveGaps: boolean
  /** A binder that already holds cards (or gaps) only. */
  start: BinderImportStart
}

export function defaultImportForm(): BinderImportForm {
  return {
    kind: 'set',
    setCode: '',
    setName: '',
    productId: '',
    productName: '',
    order: 'number',
    fill: 'owned',
    leaveGaps: true,
    start: 'next_page',
  }
}

/** Where the import lands: whether the binder is linked and already holds cards or gaps. */
export interface BinderImportContext {
  linked: boolean
  /** Holds no filled and no reserved slot — the import starts at slot 1, `start` unused. */
  empty: boolean
}

/** Whether the gaps option applies: only a linked binder filling from what you own leaves
 * anything unplaced. */
export function gapsApply(form: BinderImportForm, ctx: BinderImportContext): boolean {
  return ctx.linked && form.fill === 'owned'
}

/** The spec the form describes, or `null` until a source is chosen. Options that don't apply
 * are left out (the server's defaults), never sent as a value it would refuse. */
export function importSpec(
  form: BinderImportForm,
  ctx: BinderImportContext,
): BinderImportSpec | null {
  const source =
    form.kind === 'set'
      ? form.setCode
        ? ({ kind: 'set', code: form.setCode } as const)
        : null
      : form.productId
        ? ({ kind: 'product', id: form.productId } as const)
        : null
  if (!source) return null
  const spec: BinderImportSpec = { source, order: form.order }
  if (ctx.linked) spec.fill = form.fill
  if (gapsApply(form, ctx) && form.leaveGaps) spec.leave_gaps = true
  if (!ctx.empty) spec.start = form.start
  return spec
}

function plural(n: number, one: string, many = `${one}s`): string {
  return `${n.toLocaleString()} ${n === 1 ? one : many}`
}

/** "pages 3–5" / "page 3" — the 1-based pages `count` slots from `start` span. */
export function pageSpan(start: number, count: number, rows: number, cols: number): string {
  if (count <= 0) return ''
  const first = pageOf(start, rows, cols) + 1
  const last = pageOf(start + count - 1, rows, cols) + 1
  return last > first ? `pages ${first}–${last}` : `page ${first}`
}

export type PlanTone = 'ok' | 'warn' | 'error'

export interface PlanSummary {
  /** The facts, joined with " · " by the caller. */
  parts: string[]
  /** `error`: the import would be refused as it stands. `warn`: it needs the collection yes. */
  tone: PlanTone
  /** Why it would be refused, when it would. */
  problem: string | null
}

/** Word the dry run: "281 cards · 140 placed · 141 gaps · fits (pages 1–32)". */
export function planSummary(
  plan: BinderImportPlan,
  opts: { kind: BinderImportKind; rows: number; cols: number },
): PlanSummary {
  const parts = [
    opts.kind === 'product' ? plural(plan.total, 'guaranteed card') : plural(plan.total, 'card'),
    `${plan.placed.toLocaleString()} placed`,
  ]
  if (plan.reserved > 0) parts.push(plural(plan.reserved, 'gap'))
  let tone: PlanTone = 'ok'
  let problem: string | null = null
  if (plan.placed + plan.reserved === 0) {
    tone = 'error'
    problem =
      plan.total === 0
        ? 'Nothing to import — this has no cards.'
        : 'Nothing to import — your collection has no free copy of any of these cards.'
  } else if (!plan.fits) {
    tone = 'error'
    problem = `Doesn't fit: it needs ${plural(plan.slots_needed, 'slot')}, and only ${plan.slots_available.toLocaleString()} are left from slot ${(plan.start_position + 1).toLocaleString()}.`
  } else {
    parts.push(`fits (${pageSpan(plan.start_position, plan.slots_needed, opts.rows, opts.cols)})`)
  }
  if (plan.uncovered > 0) {
    parts.push(`adds ${plural(plan.uncovered, 'card')} to your collection`)
    if (tone === 'ok') tone = 'warn'
  }
  return { parts, tone, problem }
}
