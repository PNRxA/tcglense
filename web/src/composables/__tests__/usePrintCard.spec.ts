import { beforeEach, describe, expect, it, vi } from 'vitest'
import { computed, ref } from 'vue'
import type { Printer, PrintJob } from '@/lib/api'
import type { RenderedPrint } from '@/lib/printer/canvas'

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
  useCreatePrintJobMutation: () => {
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

const { usePrintSubmit } = await import('@/composables/usePrintCard')

const PRINT = {
  title: 'Llanowar Elves',
  raster: { width: 384, height: 8, bytes: new Uint8Array(384) },
} as unknown as RenderedPrint

const JOB = { id: 7 } as unknown as PrintJob

beforeEach(() => {
  mutation.mutateAsync.mockReset().mockResolvedValue(JOB)
  mutation.reset.mockReset()
})

describe('usePrintSubmit', () => {
  it('queues once and ignores a re-submit after the job is queued', async () => {
    const { submit, queued } = usePrintSubmit()
    await submit(PRINT, 'card-1')
    expect(queued.value).toEqual(JOB)
    await submit(PRINT, 'card-1')
    expect(mutation.mutateAsync).toHaveBeenCalledTimes(1)
  })

  it('ignores a second submit while the first is still in flight', async () => {
    let resolve!: (job: PrintJob) => void
    mutation.mutateAsync.mockReturnValueOnce(new Promise((r) => (resolve = r)))
    const { submit } = usePrintSubmit()
    const first = submit(PRINT, 'card-1')
    await submit(PRINT, 'card-1')
    resolve(JOB)
    await first
    expect(mutation.mutateAsync).toHaveBeenCalledTimes(1)
  })

  it('allows printing again after reset, and retrying after a failure', async () => {
    const { submit, reset, submitError } = usePrintSubmit()
    mutation.mutateAsync.mockRejectedValueOnce(new Error('boom'))
    await submit(PRINT, 'card-1')
    expect(submitError.value).not.toBeNull()
    await submit(PRINT, 'card-1')
    expect(mutation.mutateAsync).toHaveBeenCalledTimes(2)
    reset()
    await submit(PRINT, 'card-1')
    expect(mutation.mutateAsync).toHaveBeenCalledTimes(3)
  })
})
