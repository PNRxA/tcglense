import { request } from './client'
import type {
  EnqueuePrintJobRequest,
  PairingPreview,
  PrinterInfo,
  PrinterList,
  PrintJobInfo,
  PrintJobList,
} from './generated'

// ---------- Thermal printers (per-user, session-only) ----------
//
// A user pairs a thermal token printer with their account by approving the code it prints
// (`/printers/pair`), then queues 1-bit rasters to it. Every call is session-only (a real
// sign-in, never an API key) and the whole surface exists only when the server runs with
// `PRINTERS_ENABLED` (`printers_enabled` in `/api/config`; off = every route 404s). A flat
// per-user list, so a small hand-written client like the alerts / API-keys surfaces.

export type { PairingPreview, PrinterList, PrintJobList, PrintJobStatus } from './generated'

// The SPA's names for the generated DTOs: a printer, one print job, the enqueue body.
export type Printer = PrinterInfo
export type PrintJob = PrintJobInfo
export type CreatePrintJobRequest = EnqueuePrintJobRequest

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

/** Queue a print. 422 for a bad raster or a full queue, 404 when the printer is gone. */
export function createPrintJob(
  token: string,
  printerId: number,
  body: CreatePrintJobRequest,
): Promise<PrintJob> {
  return request<PrintJob>(`/api/printers/${printerId}/jobs`, { method: 'POST', token, body })
}

/** Cancel a still-queued job (409 once the printer has claimed it). */
export function cancelPrintJob(token: string, printerId: number, jobId: number): Promise<void> {
  return request<void>(`/api/printers/${printerId}/jobs/${jobId}`, { method: 'DELETE', token })
}
