import { beforeEach, describe, expect, it, vi } from 'vitest'
import { effectScope, ref } from 'vue'
import { useBinderImport, type BinderImportTarget } from '@/composables/useBinderImport'
import { ApiError, type BinderImportPlan, type ImportBinderRequest } from '@/lib/api'

// The import engine's consent step, modelled on the placement's: `add_to_collection` is never
// sent on its own — a dry run that says copies would be added, or a `not_in_collection` refusal
// (the stable code), parks the import on `confirm`, and only `confirmAdd` resends with the flag.
// Any other refusal is a plain error; a standalone binder never offers the step.

const mocks = vi.hoisted(() => ({ plan: null as unknown }))

vi.mock('@/composables/binderQueries', async () => {
  const { ref } = await import('vue')
  return {
    useBinderImportPreviewQuery: () => ({
      data: ref(mocks.plan),
      isFetching: ref(false),
      error: ref(null),
    }),
  }
})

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

function setup(target: Partial<BinderImportTarget> = {}) {
  const send = vi.fn<(r: ImportBinderRequest) => Promise<string>>()
  const scope = effectScope()
  const engine = scope.run(() =>
    useBinderImport({
      game: ref('mtg'),
      target: ref({ binderId: 4, linked: true, rows: 3, cols: 3, empty: true, ...target }),
      active: ref(true),
      send,
    }),
  )!
  engine.form.value = { ...engine.form.value, setCode: 'dmb', setName: 'Dummy Base Set' }
  return { engine, send }
}

beforeEach(() => {
  mocks.plan = plan()
})

describe('useBinderImport', () => {
  it('sends the spec and answers the result', async () => {
    const { engine, send } = setup()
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
    const { engine, send } = setup()
    engine.form.value = { ...engine.form.value, fill: 'all' }
    expect(await engine.submit()).toBeNull()
    expect(send).not.toHaveBeenCalled()
    expect(engine.confirm.value).toEqual({ count: 40 })

    send.mockResolvedValue('done')
    expect(await engine.confirmAdd()).toBe('done')
    expect(send).toHaveBeenCalledWith(
      expect.objectContaining({ fill: 'all', add_to_collection: true }),
    )
    expect(engine.confirm.value).toBeNull()
  })

  it('parks a not_in_collection refusal for the yes, and drops it on cancel', async () => {
    const { engine, send } = setup()
    engine.form.value = { ...engine.form.value, fill: 'all' }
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
    const { engine, send } = setup()
    send.mockRejectedValueOnce(new ApiError("Doesn't fit", 422))
    expect(await engine.submit()).toBeNull()
    expect(engine.error.value).toBe("Doesn't fit")
    expect(engine.confirm.value).toBeNull()

    const standalone = setup({ linked: false })
    standalone.send.mockRejectedValueOnce(new ApiError('x', 422, 'not_in_collection'))
    await standalone.engine.submit()
    expect(standalone.engine.confirm.value).toBeNull()
    // A standalone binder's spec never carries fill or gaps.
    expect(standalone.send.mock.calls[0]![0]).toEqual({
      source: { kind: 'set', code: 'dmb' },
      order: 'number',
    })
  })

  it('words the dry run', () => {
    mocks.plan = plan({ placed: 41, reserved: 40 })
    const { engine } = setup()
    expect(engine.summary.value?.parts.join(' · ')).toBe(
      '81 cards · 41 placed · 40 gaps · fits (pages 1–9)',
    )
  })
})
