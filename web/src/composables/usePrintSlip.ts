import { computed, ref, watch, type Ref } from 'vue'
import type { CustomSlipLimits, SlipRequest } from '@/lib/api'
import {
  customSlipFromDraft,
  emptySlipDraft,
  slipDraftIssues,
  switchSlipMode,
  type SlipChoice,
  type SlipDraft,
  type SlipDraftMode,
} from '@/lib/printerSlips'
import { slipPreviewErrorMessage } from '@/lib/printers'
import { useDebounced } from '@/composables/useDebounced'
import { useSlipPreviewQuery } from '@/composables/printerQueries'
import { usePrintSlipSubmit } from '@/composables/usePrintCard'

// The engine behind the slip dialog (`PrintSlipDialog`): the custom token's form, the live
// preview and queueing. A helper slip is a fixed spec; a custom token's spec is built from
// the form (`lib/printerSlips.ts`) and debounced before it reaches the preview query, so a
// burst of typing costs one render. Print needs the preview of the spec as it is *now* — never
// a stale debounced one — and sends exactly that spec.

/** How long typing must pause before the custom token is re-previewed. */
export const SLIP_PREVIEW_DEBOUNCE_MS = 450

function sameSpec(a: SlipRequest | null, b: SlipRequest | null): boolean {
  return JSON.stringify(a) === JSON.stringify(b)
}

/** The custom token form: the draft, its issues and its wire spec (null while invalid). */
export function useSlipForm(limits: Readonly<Ref<CustomSlipLimits>>) {
  const draft = ref<SlipDraft>(emptySlipDraft())
  const mode = computed<SlipDraftMode>({
    get: () => draft.value.mode,
    set: (next) => {
      draft.value = switchSlipMode(draft.value, next)
    },
  })
  const issues = computed(() => slipDraftIssues(draft.value, limits.value))
  const custom = computed(() => customSlipFromDraft(draft.value, limits.value))

  function clear() {
    draft.value = emptySlipDraft(draft.value.mode)
  }

  return { draft, mode, issues, custom, clear }
}

export function usePrintSlip(
  choice: Readonly<Ref<SlipChoice | null>>,
  open: Readonly<Ref<boolean>>,
  limits: Readonly<Ref<CustomSlipLimits>>,
) {
  const form = useSlipForm(limits)
  const isCustom = computed(() => choice.value?.kind === 'custom')

  /** The spec as it stands right now (null: nothing printable yet). */
  const liveSpec = computed<SlipRequest | null>(() => {
    const current = choice.value
    if (!current) return null
    if (current.kind === 'helper') return { helper: current.helper.id }
    const custom = form.custom.value
    return custom ? { custom } : null
  })
  const debouncedSpec = useDebounced(() => liveSpec.value, SLIP_PREVIEW_DEBOUNCE_MS)
  /** What the preview asks for: a helper at once, a custom token once typing pauses — and
   *  nothing for a token the form already knows is invalid. */
  const previewSpec = computed<SlipRequest | null>(() => {
    if (liveSpec.value === null || !isCustom.value) return liveSpec.value
    // Only a custom token's own debounced spec (never a helper's, lagging behind a switch).
    return debouncedSpec.value?.custom ? debouncedSpec.value : null
  })
  const preview = useSlipPreviewQuery(previewSpec, open)

  const settling = computed(() => !sameSpec(liveSpec.value, previewSpec.value))
  const rendered = computed(() => preview.data.value ?? null)
  /** The shown render answers the spec as it is now. */
  const current = computed(
    () =>
      Boolean(rendered.value) &&
      !settling.value &&
      !preview.isPlaceholderData.value &&
      !preview.isFetching.value,
  )
  const waiting = computed(
    () => liveSpec.value !== null && (settling.value || preview.isFetching.value),
  )
  const rendering = computed(() => !rendered.value && waiting.value)
  const refreshing = computed(() => Boolean(rendered.value) && waiting.value)
  // A refusal is shown only for the spec as typed: mid-edit the next render may well succeed.
  const renderError = computed(() =>
    preview.error.value && !settling.value ? slipPreviewErrorMessage(preview.error.value) : null,
  )

  const queue = usePrintSlipSubmit()
  const canPrint = computed(
    () =>
      current.value &&
      Boolean(queue.printer.value) &&
      !queue.submitting.value &&
      !queue.queued.value,
  )

  /** The spec the shown "Sent to …" is about. */
  const queuedSpec = ref<SlipRequest | null>(null)

  watch(open, (isOpen) => {
    if (isOpen) queue.reset()
  })
  // "Sent to …" speaks only for the token as it stands: once the token differs from the one
  // queued (an edit after printing — the fields are locked while it is sent, so not during),
  // the dialog offers a new print instead (the copies are kept).
  watch([liveSpec, queue.queued], ([spec, queued]) => {
    if (queued && !sameSpec(spec, queuedSpec.value)) {
      queue.queued.value = null
      queue.submitError.value = null
    }
  })

  /** The submit guard (Enter in a field submits even once the Print button is gone). */
  async function print() {
    const spec = liveSpec.value
    if (!canPrint.value || !spec) return
    queuedSpec.value = spec
    await queue.submit(spec)
  }

  return {
    form,
    isCustom,
    liveSpec,
    previewSpec,
    rendered,
    rendering,
    refreshing,
    renderError,
    canPrint,
    print,
    printers: queue.printers,
    printer: queue.printer,
    selectedId: queue.selectedId,
    copies: queue.copies,
    queued: queue.queued,
    submitError: queue.submitError,
    submitting: queue.submitting,
    /** The token's fields are locked while a print is being sent. */
    locked: queue.submitting,
  }
}
