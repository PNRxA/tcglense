import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { computed, effectScope, nextTick, ref, type Ref } from 'vue'
import type { PrintPreview, Printer, SlipRequest } from '@/lib/api'
import { DEFAULT_SLIP_LIMITS, type SlipChoice } from '@/lib/printerSlips'

// The slip dialog's engine: a custom token's spec reaches the preview only once typing pauses,
// never while the form knows it's invalid, and Print is offered only for a render of the spec
// as it stands now — then sends exactly that spec.

const PRINTER: Printer = {
  id: 1,
  name: 'Desk',
  model: null,
  firmware: null,
  created_at: '2026-12-01T00:00:00Z',
  last_seen_at: null,
  online: true,
}

const RENDER: PrintPreview = {
  title: 'Beast',
  width: 384,
  height: 400,
  raster: '',
  render: { layout: 'regular', missing_art: 0 },
} as PrintPreview

// The preview query, as the engine sees it: it hands over its spec ref; the test answers.
const preview = vi.hoisted(() => ({
  spec: null as unknown as Ref<SlipRequest | null>,
  enabled: null as unknown as Ref<boolean>,
}))
const state = {
  data: ref<PrintPreview | undefined>(undefined),
  error: ref<unknown>(null),
  isFetching: ref(false),
  isPlaceholderData: ref(false),
}
const submit = vi.fn<(slip: SlipRequest) => Promise<void>>()
const queued = ref<unknown>(null)

vi.mock('@/composables/printerQueries', () => ({
  useSlipPreviewQuery: (spec: Ref<SlipRequest | null>, enabled: Ref<boolean>) => {
    preview.spec = spec
    preview.enabled = enabled
    return state
  },
}))
vi.mock('@/composables/usePrintCard', () => ({
  usePrintSlipSubmit: () => ({
    printers: computed(() => [PRINTER]),
    printer: computed(() => PRINTER),
    selectedId: ref('1'),
    copies: ref(1),
    queued,
    submitError: ref(null),
    submitting: ref(false),
    submit,
    reset: () => {
      queued.value = null
    },
  }),
}))

const { usePrintSlip, SLIP_PREVIEW_DEBOUNCE_MS } = await import('@/composables/usePrintSlip')

function setup(choice: SlipChoice) {
  const scope = effectScope()
  const result = scope.run(() => usePrintSlip(ref(choice), ref(true), ref(DEFAULT_SLIP_LIMITS)))!
  return { ...result, stop: () => scope.stop() }
}

beforeEach(() => {
  vi.useFakeTimers()
  state.data.value = undefined
  state.error.value = null
  state.isFetching.value = false
  state.isPlaceholderData.value = false
  queued.value = null
  submit.mockReset().mockResolvedValue(undefined)
})

afterEach(() => {
  vi.useRealTimers()
})

describe('usePrintSlip', () => {
  it('previews a helper at once and prints it by id', async () => {
    const slip = setup({
      kind: 'helper',
      helper: { id: 'monarch', name: 'The Monarch', summary: '' },
    })
    expect(preview.spec.value).toEqual({ helper: 'monarch' })
    expect(slip.canPrint.value).toBe(false)
    state.data.value = RENDER
    await nextTick()
    expect(slip.canPrint.value).toBe(true)
    slip.print()
    expect(submit).toHaveBeenCalledWith({ helper: 'monarch' })
    slip.stop()
  })

  it('never previews a nameless token, and debounces typing', async () => {
    const slip = setup({ kind: 'custom' })
    expect(preview.spec.value).toBeNull()
    expect(slip.rendering.value).toBe(false)

    slip.form.draft.value = { ...slip.form.draft.value, name: 'Bea' }
    await nextTick()
    // Still settling: nothing asked yet, but the dialog says a render is coming.
    expect(preview.spec.value).toBeNull()
    expect(slip.rendering.value).toBe(true)
    vi.advanceTimersByTime(SLIP_PREVIEW_DEBOUNCE_MS - 100)
    slip.form.draft.value = { ...slip.form.draft.value, name: 'Beast', power: '3' }
    await nextTick()
    // Power without toughness: invalid, so no spec at all — even once the timer runs.
    expect(preview.spec.value).toBeNull()
    vi.advanceTimersByTime(SLIP_PREVIEW_DEBOUNCE_MS)
    expect(preview.spec.value).toBeNull()

    slip.form.draft.value = { ...slip.form.draft.value, toughness: '3' }
    await nextTick()
    vi.advanceTimersByTime(SLIP_PREVIEW_DEBOUNCE_MS - 1)
    expect(preview.spec.value).toBeNull()
    vi.advanceTimersByTime(1)
    expect(preview.spec.value).toEqual({ custom: { name: 'Beast', power: '3', toughness: '3' } })
    slip.stop()
  })

  it('offers Print only for a render of the spec as typed now', async () => {
    const slip = setup({ kind: 'custom' })
    slip.form.draft.value = { ...slip.form.draft.value, name: 'Beast' }
    await nextTick()
    vi.advanceTimersByTime(SLIP_PREVIEW_DEBOUNCE_MS)
    state.data.value = RENDER
    await nextTick()
    expect(slip.canPrint.value).toBe(true)

    // A keystroke: the shown raster is now stale until the debounce and the render catch up.
    slip.form.draft.value = { ...slip.form.draft.value, name: 'Beasts' }
    await nextTick()
    expect(slip.canPrint.value).toBe(false)
    expect(slip.refreshing.value).toBe(true)
    slip.print()
    expect(submit).not.toHaveBeenCalled()

    vi.advanceTimersByTime(SLIP_PREVIEW_DEBOUNCE_MS)
    state.isPlaceholderData.value = true
    state.isFetching.value = true
    await nextTick()
    expect(slip.canPrint.value).toBe(false)
    state.isPlaceholderData.value = false
    state.isFetching.value = false
    await nextTick()
    expect(slip.canPrint.value).toBe(true)
    slip.print()
    expect(submit).toHaveBeenCalledWith({ custom: { name: 'Beasts' } })
    slip.stop()
  })

  it('maps the copy quick start onto the custom wire shape', async () => {
    const slip = setup({ kind: 'custom' })
    slip.form.mode.value = 'copy'
    slip.form.draft.value = {
      ...slip.form.draft.value,
      copyOf: 'Sol Ring',
      text: '{T}: Add {C}{C}.',
    }
    await nextTick()
    expect(slip.liveSpec.value).toEqual({
      custom: { name: 'Copy of Sol Ring', type_line: 'Token', text: '{T}: Add {C}{C}.' },
    })
    slip.stop()
  })

  it('shows a refusal only for the spec as typed', async () => {
    const slip = setup({ kind: 'custom' })
    slip.form.draft.value = { ...slip.form.draft.value, name: 'Beast' }
    await nextTick()
    vi.advanceTimersByTime(SLIP_PREVIEW_DEBOUNCE_MS)
    const { ApiError } = await import('@/lib/api')
    state.error.value = new ApiError('too long for one strip', 422)
    await nextTick()
    expect(slip.renderError.value).toBe('too long for one strip')
    slip.form.draft.value = { ...slip.form.draft.value, name: 'Bear' }
    await nextTick()
    expect(slip.renderError.value).toBeNull()
    slip.stop()
  })
})
