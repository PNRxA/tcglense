import { computed, toValue, type MaybeRefOrGetter } from 'vue'
import { useQueryClient, type Query } from '@tanstack/vue-query'
import {
  approvePairing,
  cancelPrintJob,
  createPrintJob,
  listPrinters,
  listPrintJobs,
  previewPairing,
  renamePrinter,
  unpairPrinter,
  type ApiError,
  type CreatePrintJobRequest,
  type PairingPreview,
  type Printer,
  type PrinterList,
  type PrintJob,
  type PrintJobList,
} from '@/lib/api'
import { useAuthedMutation, useAuthedQuery } from '@/lib/queries'
import { usePrintersEnabled } from '@/composables/usePublicConfig'

// ---------- Thermal-printer query + mutation composables ----------
//
// Every read is gated twice: by the session (`useAuthedQuery` never fires signed out) and by
// `printers_enabled` from `/api/config` — with the feature off the routes don't exist, so a
// card page must never spend a request (or a 404 in the console) asking. Keys head-start with
// `printer` and every read carries `meta.authed`, so `useAuthCacheReset` drops them on an
// identity change. Option objects are intermediate variables, as in `useAlerts`, so the
// `useAuthed*` wrappers' types don't trip excess-property checks.

const PRINTERS_KEY = ['printers'] as const

function jobsKey(printerId: MaybeRefOrGetter<number>) {
  return ['printers', printerId, 'jobs'] as const
}

// ----- Reads -----

/**
 * The signed-in user's paired printers. `poll` refreshes the online/last-seen state every 30 s
 * (the management page); elsewhere the list changes only through this app's own mutations,
 * which invalidate it.
 */
export function usePrintersQuery(opts: { poll?: boolean } = {}) {
  const printersEnabled = usePrintersEnabled()
  const options = {
    queryKey: PRINTERS_KEY,
    queryFn: (token: string) => listPrinters(token),
    staleTime: 30_000,
    enabled: printersEnabled,
    refetchInterval: opts.poll ? 30_000 : (false as const),
  }
  return useAuthedQuery<PrinterList>(options)
}

/**
 * The paired printers plus the one fact most surfaces need: whether there is at least one.
 * The print button keys off `hasPrinters`; it is false while the feature is off, signed out,
 * or still loading — so the button never flashes in and back out.
 */
export function usePrinters(opts: { poll?: boolean } = {}) {
  const printersEnabled = usePrintersEnabled()
  const query = usePrintersQuery(opts)
  const printers = computed<Printer[]>(() => query.data.value?.printers ?? [])
  const hasPrinters = computed(() => printersEnabled.value && printers.value.length > 0)
  return { query, printers, hasPrinters, printersEnabled }
}

/** Whether a job is still in flight (the jobs list polls faster while one is). */
export function isLiveJob(job: Pick<PrintJob, 'status'>): boolean {
  return job.status === 'queued' || job.status === 'sent'
}

/** A printer's recent jobs; polls every 4 s while one is queued/sent, else every 30 s. */
export function usePrintJobsQuery(printerId: MaybeRefOrGetter<number>) {
  const printersEnabled = usePrintersEnabled()
  const options = {
    queryKey: jobsKey(printerId),
    queryFn: (token: string) => listPrintJobs(token, toValue(printerId)),
    staleTime: 0,
    enabled: printersEnabled,
    refetchInterval: (query: Query<PrintJobList, ApiError>) =>
      query.state.data?.jobs.some(isLiveJob) ? 4_000 : 30_000,
  }
  return useAuthedQuery<PrintJobList>(options)
}

/**
 * What a pairing code would pair. A POST on the wire, but a pure read in effect, so it is a
 * query keyed by the code: it runs as soon as a well-formed code is present (from `?code=` or
 * typed) and never caches past the page (`gcTime: 0` — a code is single-use and short-lived).
 */
export function usePairingPreviewQuery(
  code: MaybeRefOrGetter<string>,
  enabled: MaybeRefOrGetter<boolean>,
) {
  const printersEnabled = usePrintersEnabled()
  const options = {
    queryKey: ['printer-pairing', code] as const,
    queryFn: (token: string) => previewPairing(token, toValue(code)),
    staleTime: 0,
    gcTime: 0,
    retry: false,
    refetchOnWindowFocus: false,
    enabled: computed(() => printersEnabled.value && toValue(enabled)),
  }
  return useAuthedQuery<PairingPreview>(options)
}

// ----- Mutations -----

export interface ApprovePairingVars {
  code: string
  name: string
}

export function useApprovePairingMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: ApprovePairingVars) =>
      approvePairing(token, vars.code, vars.name),
    onSettled: () => qc.invalidateQueries({ queryKey: PRINTERS_KEY }),
  }
  return useAuthedMutation<Printer, ApprovePairingVars>(options)
}

export interface RenamePrinterVars {
  id: number
  name: string
}

export function useRenamePrinterMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: RenamePrinterVars) =>
      renamePrinter(token, vars.id, vars.name),
    onSettled: () => qc.invalidateQueries({ queryKey: PRINTERS_KEY, exact: true }),
  }
  return useAuthedMutation<Printer, RenamePrinterVars>(options)
}

export function useUnpairPrinterMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, id: number) => unpairPrinter(token, id),
    onSettled: (_d: void | undefined, _e: ApiError | null, id: number) => {
      qc.removeQueries({ queryKey: jobsKey(id) })
      qc.invalidateQueries({ queryKey: PRINTERS_KEY, exact: true })
    },
  }
  return useAuthedMutation<void, number>(options)
}

export interface CreatePrintJobVars {
  printerId: number
  body: CreatePrintJobRequest
}

export function useCreatePrintJobMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: CreatePrintJobVars) =>
      createPrintJob(token, vars.printerId, vars.body),
    onSettled: (_d: PrintJob | undefined, error: ApiError | null, vars: CreatePrintJobVars) => {
      qc.invalidateQueries({ queryKey: jobsKey(vars.printerId) })
      // A 404 means the printer was unpaired meanwhile: refresh the list so the picker drops it.
      if (error?.status === 404) qc.invalidateQueries({ queryKey: PRINTERS_KEY, exact: true })
    },
  }
  return useAuthedMutation<PrintJob, CreatePrintJobVars>(options)
}

export interface CancelPrintJobVars {
  printerId: number
  jobId: number
}

export function useCancelPrintJobMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: CancelPrintJobVars) =>
      cancelPrintJob(token, vars.printerId, vars.jobId),
    onSettled: (_d: void | undefined, _e: ApiError | null, vars: CancelPrintJobVars) =>
      qc.invalidateQueries({ queryKey: jobsKey(vars.printerId) }),
  }
  return useAuthedMutation<void, CancelPrintJobVars>(options)
}
