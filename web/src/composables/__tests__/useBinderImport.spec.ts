import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { effectScope, nextTick, ref } from 'vue'
import { useBinderImport, type BinderImportTarget } from '@/composables/useBinderImport'
import { ApiError, type BinderImportPlan, type ImportBinderRequest } from '@/lib/api'

// The import engine's consent step, modelled on the placement's: `add_to_collection` is never
// sent on its own — a dry run that says copies would be added, or a `not_in_collection` refusal
// (the stable code), parks the import on `confirm`, and only `confirmAdd` resends with the flag.
// Any other refusal is a plain error; a standalone binder never offers the step. The yes is
// bound to the import it was asked about (a snapshot; any form/target change drops it), and the
// dry run only ever speaks for the live form — nothing is sent while it is catching up.

const mocks = vi.hoisted(() => ({
  plan: null as unknown,
  fetching: null as null | { value: boolean },
}))

vi.mock('@/composables/binderQueries', async () => {
  const { ref } = await import('vue')
  return {
    useBinderImportPreviewQuery: () => {
      const isFetching = ref(false)
      mocks.fetching = isFetching
      return { data: ref(mocks.plan), isFetching, error: ref(null) }
    },
  }
})

/** Let the dry run's debounce settle on the form as it stands. */
async function settle() {
  await nextTick()
  vi.advanceTimersByTime(300)
  await nextTick()
}

function plan(over: Partial<BinderImportPlan> = {}): BinderImportPlan {
  return {
    source_name: 'Dummy Base Set',
    total: 81,
    placed: 81,
    reserved: 0,
    uncovered: 0,
    start_position: 0,
    slots_needed: 81,
    slots_available: 1080,
    fits: true,
    ...over,
  }
}

async function setup(target: Partial<BinderImportTarget> = {}) {
  const send = vi.fn<(r: ImportBinderRequest) => Promise<string>>()
  const scope = effectScope()
  const targetRef = ref<BinderImportTarget>({
    binderId: 4,
    linked: true,
    rows: 3,
    cols: 3,
    empty: true,
    ...target,
  })
  const engine = scope.run(() =>
    useBinderImport({ game: ref('mtg'), target: targetRef, active: ref(true), send }),
  )!
  engine.form.value = { ...engine.form.value, setCode: 'dmb', setName: 'Dummy Base Set' }
  await settle()
  return { engine, send, target: targetRef }
}

beforeEach(() => {
  vi.useFakeTimers()
  mocks.plan = plan()
})

afterEach(() => {
  vi.useRealTimers()
})

describe('useBinderImport', () => {
  it('sends the spec and answers the result', async () => {
    const { engine, send } = await setup()
    send.mockResolvedValue('done')
    expect(await engine.submit()).toBe('done')
    expect(send).toHaveBeenCalledWith({
      source: { kind: 'set', code: 'dmb' },
      order: 'number',
      fill: 'owned',
      leave_gaps: true,
    })
  })

  it('asks first when the dry run says copies would be added', async () => {
    mocks.plan = plan({ uncovered: 40 })
    const { engine, send } = await setup()
    engine.form.value = { ...engine.form.value, fill: 'all' }
    await settle()
    expect(await engine.submit()).toBeNull()
    expect(send).not.toHaveBeenCalled()
    expect(engine.confirm.value).toEqual({ count: 40, request: expect.anything() })

    send.mockResolvedValue('done')
    expect(await engine.confirmAdd()).toBe('done')
    expect(send).toHaveBeenCalledWith(
      expect.objectContaining({ fill: 'all', add_to_collection: true }),
    )
    expect(engine.confirm.value).toBeNull()
  })

  it('parks a not_in_collection refusal for the yes, and drops it on cancel', async () => {
    const { engine, send } = await setup()
    engine.form.value = { ...engine.form.value, fill: 'all' }
    await settle()
    send.mockRejectedValueOnce(new ApiError('not covered', 422, 'not_in_collection'))
    expect(await engine.submit()).toBeNull()
    expect(send).toHaveBeenCalledTimes(1)
    expect(send.mock.calls[0]![0]).not.toHaveProperty('add_to_collection')
    expect(engine.confirm.value).not.toBeNull()
    expect(engine.error.value).toBe('')
    engine.cancelConfirm()
    expect(await engine.confirmAdd()).toBeNull()
    expect(send).toHaveBeenCalledTimes(1)
  })

  it('treats other refusals, and any refusal on a standalone binder, as errors', async () => {
    const { engine, send } = await setup()
    send.mockRejectedValueOnce(new ApiError("Doesn't fit", 422))
    expect(await engine.submit()).toBeNull()
    expect(engine.error.value).toBe("Doesn't fit")
    expect(engine.confirm.value).toBeNull()

    const standalone = await setup({ linked: false })
    standalone.send.mockRejectedValueOnce(new ApiError('x', 422, 'not_in_collection'))
    await standalone.engine.submit()
    expect(standalone.engine.confirm.value).toBeNull()
    // A standalone binder's spec never carries fill or gaps.
    expect(standalone.send.mock.calls[0]![0]).toEqual({
      source: { kind: 'set', code: 'dmb' },
      order: 'number',
    })
  })

  it('sends exactly the import the yes was for', async () => {
    mocks.plan = plan({ uncovered: 40 })
    const { engine, send } = await setup()
    engine.form.value = { ...engine.form.value, fill: 'all', order: 'name' }
    await settle()
    await engine.submit()
    const asked = engine.confirm.value!.request
    expect(asked).toEqual({ source: { kind: 'set', code: 'dmb' }, order: 'name', fill: 'all' })

    send.mockResolvedValue('done')
    await engine.confirmAdd()
    expect(send).toHaveBeenCalledTimes(1)
    expect(send).toHaveBeenCalledWith({ ...asked, add_to_collection: true })
  })

  it('drops the yes when the form or the target changes', async () => {
    mocks.plan = plan({ uncovered: 40 })
    const { engine, send, target } = await setup()
    engine.form.value = { ...engine.form.value, fill: 'all' }
    await settle()
    await engine.submit()
    expect(engine.confirm.value).not.toBeNull()
    engine.form.value = { ...engine.form.value, setCode: 'dmx', setName: 'Other' }
    expect(engine.confirm.value).toBeNull()
    expect(await engine.confirmAdd()).toBeNull()

    await settle()
    await engine.submit()
    expect(engine.confirm.value).not.toBeNull()
    target.value = { ...target.value, binderId: 9 }
    expect(engine.confirm.value).toBeNull()

    await settle()
    await engine.submit()
    target.value = { ...target.value, rows: 4 }
    expect(engine.confirm.value).toBeNull()
    expect(await engine.confirmAdd()).toBeNull()
    expect(send).not.toHaveBeenCalled()
  })

  it('never answers with the previous form’s dry run, and sends nothing while pending', async () => {
    mocks.plan = plan({ uncovered: 40 })
    const { engine, send } = await setup()
    engine.form.value = { ...engine.form.value, fill: 'all' }
    await settle()
    expect(engine.plan.value?.uncovered).toBe(40)

    // Mid-debounce: the answer on hand is the old form's.
    engine.form.value = { ...engine.form.value, order: 'name' }
    await nextTick()
    expect(engine.previewPending.value).toBe(true)
    expect(engine.plan.value).toBeNull()
    expect(await engine.submit()).toBeNull()
    expect(engine.confirm.value).toBeNull()

    // Settled but the new key is still fetching.
    await settle()
    mocks.fetching!.value = true
    expect(engine.previewPending.value).toBe(true)
    expect(engine.plan.value).toBeNull()
    expect(await engine.submit()).toBeNull()

    mocks.fetching!.value = false
    await engine.submit()
    expect(engine.confirm.value).not.toBeNull()
    mocks.fetching!.value = true
    expect(await engine.confirmAdd()).toBeNull()
    expect(send).not.toHaveBeenCalled()
  })

  it('words the dry run', async () => {
    mocks.plan = plan({ placed: 41, reserved: 40 })
    const { engine } = await setup()
    expect(engine.summary.value?.parts.join(' · ')).toBe(
      '81 cards · 41 placed · 40 gaps · fits (pages 1–9)',
    )
  })
})
