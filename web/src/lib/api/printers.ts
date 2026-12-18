import { request } from './client'
import type {
  PairingPreview,
  PrintCardRequest,
  PrintCardResponse,
  PrintPreview,
  PrinterInfo,
  PrinterList,
  PrintJobInfo,
  PrintJobList,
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

/**
 * Normalise a typed or scanned pairing code: case-insensitive, dashes and spaces dropped,
 * shown as `XXXX-XXXX`. The server matches the same way, so this is presentation only.
 */
export function normalizePairingCode(raw: string): string {
  const compact = raw.toUpperCase().replace(/[\s-]+/g, '')
  return compact.length > 4 ? `${compact.slice(0, 4)}-${compact.slice(4)}` : compact
}

/** Whether a (normalised) code has the contract's shape: 8 chars from the unambiguous alphabet. */
export function isPairingCodeShaped(code: string): boolean {
  return /^[A-HJ-NP-Z2-9]{4}-?[A-HJ-NP-Z2-9]{4}$/.test(code)
}

/** The signed-in user's paired printers. */
export function listPrinters(token: string): Promise<PrinterList> {
  return request<PrinterList>('/api/printers', { token })
}

/** What a pairing code would pair (generic 404 when unknown / expired / used). */
export function previewPairing(token: string, code: string): Promise<PairingPreview> {
  return request<PairingPreview>('/api/printers/pairing/preview', {
    method: 'POST',
    token,
    body: { code },
  })
}

/** Approve a pairing code under a name; resolves to the new printer. */
export function approvePairing(token: string, code: string, name: string): Promise<Printer> {
  return request<Printer>('/api/printers/pairing/approve', {
    method: 'POST',
    token,
    body: { code, name },
  })
}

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

/** Queue the calibration test print (rendered by the server). */
export function testPrint(token: string, printerId: number): Promise<PrintJob> {
  return request<PrintJob>(`/api/printers/${printerId}/test-print`, { method: 'POST', token })
}

/** Cancel a still-queued job (409 once the printer has claimed it). */
export function cancelPrintJob(token: string, printerId: number, jobId: number): Promise<void> {
  return request<void>(`/api/printers/${printerId}/jobs/${jobId}`, { method: 'DELETE', token })
}
