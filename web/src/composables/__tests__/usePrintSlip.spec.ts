import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { computed, effectScope, isRef, nextTick, ref, type Ref } from 'vue'
import { ApiError, type PrintPreview, type Printer, type SlipRequest } from '@/lib/api'
import { DEFAULT_SLIP_LIMITS, type SlipChoice, type SlipDraft } from '@/lib/printerSlips'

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
const JOB = { job: { id: 7 } }
// The queue, as the engine sees it: `submit` resolves to a queued job unless a test holds it.
const queued = ref<unknown>(null)
const submitting = ref(false)
const submitError = ref<string | null>(null)
const submit = vi.fn<(slip: SlipRequest) => Promise<void>>()
async function queueJob() {
  submitting.value = true
  queued.value = JOB
  submitting.value = false
}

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
    submitError,
    submitting,
    submit,
    reset: () => {
      queued.value = null
      submitError.value = null
    },
  }),
}))

const { usePrintSlip, SLIP_PREVIEW_DEBOUNCE_MS } = await import('@/composables/usePrintSlip')

function setup(choice: SlipChoice | Ref<SlipChoice | null>, open = ref(true)) {
  const scope = effectScope()
  const choiceRef = isRef(choice) ? choice : ref<SlipChoice | null>(choice)
  const result = scope.run(() => usePrintSlip(choiceRef, open, ref(DEFAULT_SLIP_LIMITS)))!
  return { ...result, stop: () => scope.stop() }
}

/** Type into the custom form and let the debounce and the render settle. */
async function typeAndSettle(
  slip: ReturnType<typeof setup>,
  fields: Partial<SlipDraft>,
): Promise<void> {
  slip.form.draft.value = { ...slip.form.draft.value, ...fields }
  await nextTick()
  vi.advanceTimersByTime(SLIP_PREVIEW_DEBOUNCE_MS)
  state.data.value = RENDER
  await nextTick()
}

beforeEach(() => {
  vi.useFakeTimers()
  state.data.value = undefined
  state.error.value = null
  state.isFetching.value = false
  state.isPlaceholderData.value = false
  queued.value = null
  submitting.value = false
  submitError.value = null
  submit.mockReset().mockImplementation(queueJob)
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

  it('shows a refusal it could not foresee legibly in place of the preview', async () => {
    const slip = setup({ kind: 'custom' })
    await typeAndSettle(slip, { name: 'Dragon 🐉' })
    state.data.value = undefined
    const { ApiError } = await import('@/lib/api')
    state.error.value = new ApiError('name: the printer can’t print “🐉”', 422)
    await nextTick()
    expect(slip.renderError.value).toBe('name: the printer can’t print “🐉”')
    expect(slip.canPrint.value).toBe(false)
    slip.stop()
  })

  it('offers a new print once the token is edited after printing, and sends the new spec', async () => {
    const slip = setup({ kind: 'custom' })
    await typeAndSettle(slip, { name: 'Beast' })
    await slip.print()
    expect(slip.queued.value).toEqual(JOB)
    expect(slip.canPrint.value).toBe(false)

    submitError.value = 'old'
    await typeAndSettle(slip, { name: 'Bear', power: '2', toughness: '2' })
    expect(slip.queued.value).toBeNull()
    expect(slip.submitError.value).toBeNull()
    expect(slip.canPrint.value).toBe(true)
    await slip.print()
    expect(submit).toHaveBeenLastCalledWith({
      custom: { name: 'Bear', power: '2', toughness: '2' },
    })
    expect(submit).toHaveBeenCalledTimes(2)
    slip.stop()
  })

  it('locks the fields while sending and never says "Sent" for a token edited meanwhile', async () => {
    let finish!: () => void
    submit.mockImplementationOnce(
      () =>
        new Promise<void>((resolve) => {
          submitting.value = true
          finish = () => {
            queued.value = JOB
            submitting.value = false
            resolve()
          }
        }),
    )
    const slip = setup({ kind: 'custom' })
    await typeAndSettle(slip, { name: 'Beast' })
    const printing = slip.print()
    expect(slip.locked.value).toBe(true)
    // Locked in the dialog; an edit that slips through anyway is never reported as sent.
    slip.form.draft.value = { ...slip.form.draft.value, name: 'Bear' }
    await nextTick()
    finish()
    await printing
    await nextTick()
    expect(slip.locked.value).toBe(false)
    expect(slip.queued.value).toBeNull()
    slip.stop()
  })

  it('resets the queue state when the dialog opens again', async () => {
    const open = ref(true)
    const slip = setup({ kind: 'helper', helper: { id: 'ring', name: 'Ring', summary: '' } }, open)
    state.data.value = RENDER
    await nextTick()
    await slip.print()
    expect(slip.queued.value).toEqual(JOB)
    open.value = false
    await nextTick()
    open.value = true
    await nextTick()
    expect(slip.queued.value).toBeNull()
    expect(slip.canPrint.value).toBe(true)
    slip.stop()
  })

  it('never previews a helper’s lagging spec after a switch to the custom token', async () => {
    const choice = ref<SlipChoice | null>({
      kind: 'helper',
      helper: { id: 'monarch', name: 'The Monarch', summary: '' },
    })
    const slip = setup(choice)
    state.data.value = RENDER
    await nextTick()
    expect(slip.canPrint.value).toBe(true)

    // A valid draft kept from earlier: the debounced spec still holds the helper's.
    slip.form.draft.value = { ...slip.form.draft.value, name: 'Beast' }
    choice.value = { kind: 'custom' }
    await nextTick()
    expect(preview.spec.value).toBeNull()
    expect(slip.canPrint.value).toBe(false)
    vi.advanceTimersByTime(SLIP_PREVIEW_DEBOUNCE_MS)
    await nextTick()
    expect(preview.spec.value).toEqual({ custom: { name: 'Beast' } })
    expect(slip.canPrint.value).toBe(true)
    slip.stop()
  })

  it('previews and prints with the chosen art, and without it once removed', async () => {
    const slip = setup({ kind: 'custom' })
    const art = {
      game: 'mtg',
      cardId: 'card-1',
      name: 'Garruk’s Packleader',
      setCode: 'm11',
      setName: 'Magic 2011',
      collectorNumber: '174',
    }
    await typeAndSettle(slip, { name: 'Beast', art })
    const spec = { custom: { name: 'Beast', art: { game: 'mtg', card_id: 'card-1' } } }
    expect(preview.spec.value).toEqual(spec)
    await slip.print()
    expect(submit).toHaveBeenCalledWith(spec)
    await nextTick()
    expect(slip.queued.value).toEqual(JOB)

    // A different slip: "Sent to …" no longer speaks for it.
    await typeAndSettle(slip, { art: null })
    expect(preview.spec.value).toEqual({ custom: { name: 'Beast' } })
    expect(slip.queued.value).toBeNull()
    slip.stop()
  })

  it('says it is the art that is gone when the preview is a 404', async () => {
    const slip = setup({ kind: 'custom' })
    await typeAndSettle(slip, { name: 'Beast' })
    state.error.value = new ApiError("card 'card-1' not found", 404)
    await nextTick()
    expect(slip.renderError.value).toContain('Choose other art')
    slip.stop()
  })
})
