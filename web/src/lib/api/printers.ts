import { request } from './client'
import { makeDevicePairingApi } from './devicePairing'
import type {
  PrintCardRequest,
  PrintCardResponse,
  PrintPreview,
  PrinterInfo,
  PrinterList,
  PrintJobInfo,
  PrintJobList,
  PrintSlipRequest,
  SlipCatalog,
  SlipRequest,
} from './generated'

// ---------- Thermal printers (per-user) ----------
//
// A user pairs a thermal token printer with their account by approving the code it prints
// (`/printers/pair`), then prints cards on it. The server renders every print — a card, its
// preview, the test print — so the SPA only asks for one and paints the raster it gets back.
// The whole surface exists only when the server runs with `PRINTERS_ENABLED`
// (`printers_enabled` in `/api/config`; off = every route 404s). A flat per-user list, so a
// small hand-written client like the alerts / API-keys surfaces.

export type {
  PairingPreview,
  PrinterList,
  PrintCardRequest,
  PrintCardResponse,
  PrintJobList,
  PrintJobStatus,
  PrintPreview,
  PrintRenderInfo,
  CustomSlipLimits,
  CustomSlipRequest,
  HelperSlipInfo,
  PrintSlipRequest,
  SlipCatalog,
  SlipRequest,
} from './generated'

// The SPA's names for the generated DTOs: a printer, one print job. (The raw-raster enqueue,
// `POST /api/printers/{id}/jobs`, is for API clients printing their own artwork; the SPA
// prints cards through `printCard`.)
export type Printer = PrinterInfo
export type PrintJob = PrintJobInfo

/** Most printers one account may pair (a further approval is a 422). */
export const MAX_PRINTERS = 5
/** Most copies one job may ask for. */
export const MAX_PRINT_COPIES = 10

/** The signed-in user's paired printers. */
export function listPrinters(token: string): Promise<PrinterList> {
  return request<PrinterList>('/api/printers', { token })
}

// The printer's pairing calls: the shared device flow, rooted at `/api/printers`.
const pairing = makeDevicePairingApi<Printer>('/api/printers')

/** What a printer's pairing code would pair (generic 404 when unknown / expired / used). */
export const previewPairing = pairing.previewPairing

/** Approve a printer's pairing code under a name; resolves to the new printer. */
export const approvePairing = pairing.approvePairing

/** Rename a printer. */
export function renamePrinter(token: string, id: number, name: string): Promise<Printer> {
  return request<Printer>(`/api/printers/${id}`, { method: 'PATCH', token, body: { name } })
}

/** Unpair a printer: its credential dies at once and its queue is dropped. */
export function unpairPrinter(token: string, id: number): Promise<void> {
  return request<void>(`/api/printers/${id}`, { method: 'DELETE', token })
}

/** A printer's recent jobs, newest first (≤ 50). */
export function listPrintJobs(token: string, printerId: number): Promise<PrintJobList> {
  return request<PrintJobList>(`/api/printers/${printerId}/jobs`, { token })
}

/** Print a catalog card (the server renders it). 422 for a too-long card or a full queue. */
export function printCard(
  token: string,
  printerId: number,
  body: PrintCardRequest,
): Promise<PrintCardResponse> {
  return request<PrintCardResponse>(`/api/printers/${printerId}/print`, {
    method: 'POST',
    token,
    body,
  })
}

/** Exactly the raster printing `cardId` would queue — the print dialog's preview. */
export function previewPrint(token: string, game: string, cardId: string): Promise<PrintPreview> {
  const params = new URLSearchParams({ game, card_id: cardId })
  return request<PrintPreview>(`/api/printers/preview?${params}`, { token })
}

/** The printable slips: the tabletop helpers and the custom token's field limits. */
export function listSlips(token: string): Promise<SlipCatalog> {
  return request<SlipCatalog>('/api/printers/slips', { token })
}

/** Exactly the raster printing this slip would queue (a POST: a custom token's text does not
 *  belong in a URL; it writes nothing). 422 for a bad field or a slip too long for one strip. */
export function previewSlip(token: string, body: SlipRequest): Promise<PrintPreview> {
  return request<PrintPreview>('/api/printers/slips/preview', { method: 'POST', token, body })
}

/** Print a helper slip or a custom token (the server renders it; the job has no card). */
export function printSlip(
  token: string,
  printerId: number,
  body: PrintSlipRequest,
): Promise<PrintCardResponse> {
  return request<PrintCardResponse>(`/api/printers/${printerId}/slips`, {
    method: 'POST',
    token,
    body,
  })
}

/** Queue the calibration test print (rendered by the server). */
export function testPrint(token: string, printerId: number): Promise<PrintJob> {
  return request<PrintJob>(`/api/printers/${printerId}/test-print`, { method: 'POST', token })
}

/** Cancel a still-queued job (409 once the printer has claimed it). */
export function cancelPrintJob(token: string, printerId: number, jobId: number): Promise<void> {
  return request<void>(`/api/printers/${printerId}/jobs/${jobId}`, { method: 'DELETE', token })
}
