import { beforeEach, describe, expect, it, vi } from 'vitest'
import { computed, ref } from 'vue'
import type { Printer, PrintCardResponse } from '@/lib/api'

// After a job is queued the dialog drops its Print button but keeps a form with one text field
// (Copies), so Enter implicitly submits again. `submit` itself must refuse while a job is in
// flight or once one is queued (until `reset`), or a stray Enter prints a duplicate.

const PRINTER: Printer = {
  id: 1,
  name: 'Desk',
  model: 'atom-printer',
  firmware: '0.1.0',
  created_at: '2026-12-01T00:00:00Z',
  last_seen_at: null,
  online: true,
}

const mutation = vi.hoisted(() => ({
  mutateAsync: vi.fn<(vars: unknown) => Promise<unknown>>(),
  reset: vi.fn<() => void>(),
}))

vi.mock('@/composables/printerQueries', () => ({
  usePrinters: () => ({ printers: computed(() => [PRINTER]), query: {} }),
  useTestPrintMutation: () => ({}),
  usePrintSlipMutation: () => ({
    isPending: ref(false),
    reset: mutation.reset,
    mutateAsync: mutation.mutateAsync,
  }),
  usePrintCardMutation: () => {
    const isPending = ref(false)
    return {
      isPending,
      reset: mutation.reset,
      mutateAsync: async (vars: unknown) => {
        isPending.value = true
        try {
          return await mutation.mutateAsync(vars)
        } finally {
          isPending.value = false
        }
      },
    }
  },
}))
vi.mock('@/stores/printerPreferences', () => ({
  usePrinterPreferencesStore: () => ({
    lastPrinterId: null,
    remember: vi.fn<(id: number) => void>(),
  }),
}))

const { usePrintSlipSubmit, usePrintSubmit } = await import('@/composables/usePrintCard')

const JOB = { job: { id: 7 } } as unknown as PrintCardResponse

beforeEach(() => {
  mutation.mutateAsync.mockReset().mockResolvedValue(JOB)
  mutation.reset.mockReset()
})

describe('usePrintSubmit', () => {
  it('queues once and ignores a re-submit after the job is queued', async () => {
    const { submit, queued } = usePrintSubmit()
    await submit('mtg', 'card-1')
    expect(queued.value).toEqual(JOB)
    await submit('mtg', 'card-1')
    expect(mutation.mutateAsync).toHaveBeenCalledTimes(1)
  })

  it('ignores a second submit while the first is still in flight', async () => {
    let resolve!: (job: PrintCardResponse) => void
    mutation.mutateAsync.mockReturnValueOnce(new Promise((r) => (resolve = r)))
    const { submit } = usePrintSubmit()
    const first = submit('mtg', 'card-1')
    await submit('mtg', 'card-1')
    resolve(JOB)
    await first
    expect(mutation.mutateAsync).toHaveBeenCalledTimes(1)
  })

  it('allows printing again after reset, and retrying after a failure', async () => {
    const { submit, reset, submitError } = usePrintSubmit()
    mutation.mutateAsync.mockRejectedValueOnce(new Error('boom'))
    await submit('mtg', 'card-1')
    expect(submitError.value).not.toBeNull()
    await submit('mtg', 'card-1')
    expect(mutation.mutateAsync).toHaveBeenCalledTimes(2)
    reset()
    await submit('mtg', 'card-1')
    expect(mutation.mutateAsync).toHaveBeenCalledTimes(3)
  })
})

describe('usePrintSubmit body', () => {
  it('sends the card id, game and clamped copies — never a raster', async () => {
    const { submit, copies } = usePrintSubmit()
    copies.value = 42
    await submit('mtg', 'card-9')
    expect(mutation.mutateAsync).toHaveBeenCalledWith({
      printerId: 1,
      game: 'mtg',
      cardId: 'card-9',
      copies: 10,
    })
  })
})

describe('usePrintSlipSubmit', () => {
  it('sends the slip as given with clamped copies, once', async () => {
    const { submit, copies, queued } = usePrintSlipSubmit()
    copies.value = 0
    await submit({ helper: 'monarch' })
    expect(mutation.mutateAsync).toHaveBeenCalledWith({
      printerId: 1,
      slip: { helper: 'monarch' },
      copies: 1,
    })
    expect(queued.value).toEqual(JOB)
    await submit({ helper: 'monarch' })
    expect(mutation.mutateAsync).toHaveBeenCalledTimes(1)
  })
})
