import { computed, toValue, type MaybeRefOrGetter, type Ref } from 'vue'
import { useQueryClient, type Query, type QueryKey } from '@tanstack/vue-query'
import {
  approvePairing,
  assistPrint,
  cancelPrintJob,
  listPrinters,
  listPrintJobs,
  listSlips,
  previewPairing,
  previewPrint,
  previewSlip,
  printCard,
  printSlip,
  renamePrinter,
  testPrint,
  transcribePrintRequest,
  unpairPrinter,
  type ApiError,
  type PrintAssistRequest,
  type PrintAssistResponse,
  type PrintCardResponse,
  type PrintPreview,
  type PrintTranscript,
  type Printer,
  type PrinterList,
  type PrintJob,
  type PrintJobList,
  type SlipCatalog,
  type SlipRequest,
} from '@/lib/api'
import { useAuthedMutation, useAuthedQuery } from '@/lib/queries'
import { makePairedDeviceQueries } from '@/composables/pairedDeviceQueries'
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
 * Exactly the raster a print of the card would send — rendered by the server (the one print
 * renderer), so the preview is the print. Keyed on the game and card; a card's print only
 * changes with a catalog re-sync, so it stays fresh for ten minutes and is not refetched on
 * focus. No retry: a 422 (too long for one strip) is the answer, not a hiccup.
 */
export function usePrintPreviewQuery(
  game: MaybeRefOrGetter<string>,
  cardId: MaybeRefOrGetter<string>,
  enabled: MaybeRefOrGetter<boolean>,
) {
  const printersEnabled = usePrintersEnabled()
  const options = {
    queryKey: ['printers', 'preview', game, cardId] as const,
    queryFn: (token: string) => previewPrint(token, toValue(game), toValue(cardId)),
    staleTime: 10 * 60_000,
    retry: false,
    refetchOnWindowFocus: false,
    enabled: computed(() => printersEnabled.value && toValue(enabled)),
  }
  return useAuthedQuery<PrintPreview>(options)
}

/**
 * The printable slips (the tabletop helpers and the custom token's limits). Fixed in the
 * server's code, so it is fetched once a session and kept.
 */
export function useSlipCatalogQuery() {
  const printersEnabled = usePrintersEnabled()
  const options = {
    queryKey: ['printers', 'slips'] as const,
    queryFn: (token: string) => listSlips(token),
    staleTime: Infinity,
    refetchOnWindowFocus: false,
    enabled: printersEnabled,
  }
  return useAuthedQuery<SlipCatalog>(options)
}

const SLIP_PREVIEW_KEY = ['printers', 'slip-preview'] as const

function isCustomSlipKey(key: QueryKey | undefined): boolean {
  const spec = key?.[SLIP_PREVIEW_KEY.length] as SlipRequest | null | undefined
  return Boolean(spec?.custom)
}

/**
 * Exactly the raster printing a slip would send. A POST on the wire but a pure read (it writes
 * nothing), so it is a query keyed by the spec ref itself (never its `.value`); the raster is a
 * pure function of the spec, so it never goes stale. `spec` null (the form isn't valid yet) never asks. While a custom token is re-previewed the
 * last raster stays on screen (placeholder data) — but only from one custom token to the
 * next, never a helper's raster under another slip's title. No retry: a 422 is the answer.
 */
export function useSlipPreviewQuery(
  spec: Readonly<Ref<SlipRequest | null>>,
  enabled: MaybeRefOrGetter<boolean>,
) {
  const printersEnabled = usePrintersEnabled()
  const options = {
    queryKey: [...SLIP_PREVIEW_KEY, spec] as const,
    queryFn: (token: string) => previewSlip(token, spec.value!),
    staleTime: Infinity,
    retry: false,
    refetchOnWindowFocus: false,
    placeholderData: (previous: PrintPreview | undefined, previousQuery?: Query) =>
      spec.value?.custom && isCustomSlipKey(previousQuery?.queryKey) ? previous : undefined,
    enabled: computed(() => printersEnabled.value && toValue(enabled) && spec.value !== null),
  }
  return useAuthedQuery<PrintPreview>(options)
}

// ----- Mutations -----

const device = makePairedDeviceQueries<Printer>({
  listKey: PRINTERS_KEY,
  pairingKey: 'printer-pairing',
  useEnabled: usePrintersEnabled,
  api: {
    previewPairing,
    approvePairing,
    rename: renamePrinter,
    unpair: unpairPrinter,
  },
  afterUnpair: (qc, id) => qc.removeQueries({ queryKey: jobsKey(id) }),
})

/** The pairing, rename and unpair hooks every device kind shares. */
export const usePairingPreviewQuery = device.usePairingPreview
export const useApprovePairingMutation = device.useApprove
export const useRenamePrinterMutation = device.useRename
export const useUnpairPrinterMutation = device.useUnpair

export interface PrintCardVars {
  printerId: number
  game: string
  cardId: string
  copies: number
}

/** Print a card: the server renders it and queues it on the printer. Offline it fails at once:
 *  a paused print would come out later, unasked. */
export function usePrintCardMutation() {
  const qc = useQueryClient()
  const options = {
    networkMode: 'always' as const,
    mutationFn: (token: string, vars: PrintCardVars) =>
      printCard(token, vars.printerId, {
        game: vars.game,
        card_id: vars.cardId,
        copies: vars.copies,
      }),
    onSettled: (_d: PrintCardResponse | undefined, error: ApiError | null, vars: PrintCardVars) =>
      afterQueue(qc, vars.printerId, error),
  }
  return useAuthedMutation<PrintCardResponse, PrintCardVars>(options)
}

export interface PrintSlipVars {
  printerId: number
  slip: SlipRequest
  copies: number
}

/** Print a helper slip or a custom token: the server renders it and queues it. Offline it fails
 *  at once, like the card print. */
export function usePrintSlipMutation() {
  const qc = useQueryClient()
  const options = {
    networkMode: 'always' as const,
    mutationFn: (token: string, vars: PrintSlipVars) =>
      printSlip(token, vars.printerId, { ...vars.slip, copies: vars.copies }),
    onSettled: (_d: PrintCardResponse | undefined, error: ApiError | null, vars: PrintSlipVars) =>
      afterQueue(qc, vars.printerId, error),
  }
  return useAuthedMutation<PrintCardResponse, PrintSlipVars>(options)
}

export interface AssistPrintVars {
  body: PrintAssistRequest
  signal?: AbortSignal
}

/** Ask the print assistant. It queues nothing, so nothing is invalidated; offline it fails at
 *  once rather than waiting to ask later. */
export function useAssistPrintMutation() {
  const options = {
    networkMode: 'always' as const,
    mutationFn: (token: string, vars: AssistPrintVars) =>
      assistPrint(token, vars.body, vars.signal),
  }
  return useAuthedMutation<PrintAssistResponse, AssistPrintVars>(options)
}

export interface TranscribeVars {
  clip: Blob
  lifeSessionId?: number
  signal?: AbortSignal
}

/** Turn a spoken request into text. */
export function useTranscribePrintRequestMutation() {
  const options = {
    networkMode: 'always' as const,
    mutationFn: (token: string, vars: TranscribeVars) =>
      transcribePrintRequest(token, vars.clip, vars.lifeSessionId, vars.signal),
  }
  return useAuthedMutation<PrintTranscript, TranscribeVars>(options)
}

/** Queue the calibration test print on a printer (rendered by the server). */
export function useTestPrintMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, printerId: number) => testPrint(token, printerId),
    onSettled: (_d: PrintJob | undefined, error: ApiError | null, printerId: number) =>
      afterQueue(qc, printerId, error),
  }
  return useAuthedMutation<PrintJob, number>(options)
}

/** After queueing: refresh that printer's jobs; a 404 means it was unpaired meanwhile, so the
 *  printer list refreshes too and the picker drops it. */
function afterQueue(
  qc: ReturnType<typeof useQueryClient>,
  printerId: number,
  error: ApiError | null,
) {
  qc.invalidateQueries({ queryKey: jobsKey(printerId) })
  if (error?.status === 404) qc.invalidateQueries({ queryKey: PRINTERS_KEY, exact: true })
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
