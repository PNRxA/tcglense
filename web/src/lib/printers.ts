import { ApiError, type PrintJobStatus, type Printer } from '@/lib/api'

// Presentation rules for the thermal-printer pages — pure, so they're unit-tested apart from
// the views: job-status chips (design tokens only), last-seen wording, and the readable
// messages for the API's refusals.

export interface StatusChip {
  label: string
  /** Chip classes over the status tokens (`bg-<token>/15 text-<token>`), never palette classes. */
  classes: string
}

const MUTED_CHIP = 'bg-muted text-muted-foreground'

export const JOB_STATUS_CHIPS: Readonly<Record<PrintJobStatus, StatusChip>> = {
  queued: { label: 'Queued', classes: 'bg-info/15 text-info' },
  sent: { label: 'Printing', classes: 'bg-warning/15 text-warning' },
  printed: { label: 'Printed', classes: 'bg-success/15 text-success' },
  failed: { label: 'Failed', classes: 'bg-destructive/15 text-destructive' },
  expired: { label: 'Expired', classes: MUTED_CHIP },
  canceled: { label: 'Canceled', classes: MUTED_CHIP },
}

/** The chip for a job status (an unknown future status reads as itself, muted). */
export function jobStatusChip(status: string): StatusChip {
  return JOB_STATUS_CHIPS[status as PrintJobStatus] ?? { label: status, classes: MUTED_CHIP }
}

/** A compact "how long ago" for a timestamp (`just now`, `5 min ago`, `3 h ago`, a date). */
export function timeAgo(iso: string | null, now: number = Date.now()): string | null {
  if (!iso) return null
  const then = new Date(iso).getTime()
  if (Number.isNaN(then)) return null
  const seconds = Math.max(0, Math.round((now - then) / 1000))
  if (seconds < 60) return 'just now'
  const minutes = Math.round(seconds / 60)
  if (minutes < 60) return `${minutes} min ago`
  const hours = Math.round(minutes / 60)
  if (hours < 24) return `${hours} h ago`
  return new Date(then).toLocaleDateString(undefined, {
    year: 'numeric',
    month: 'short',
    day: 'numeric',
  })
}

/** The printer's connection line: online, when it was last seen, or never. */
export function printerPresence(
  printer: Pick<Printer, 'online' | 'last_seen_at'>,
  now?: number,
): StatusChip & { detail: string | null } {
  if (printer.online)
    return { label: 'Online', classes: 'bg-success/15 text-success', detail: null }
  const ago = timeAgo(printer.last_seen_at, now)
  return {
    label: 'Offline',
    classes: MUTED_CHIP,
    detail: ago ? `Last seen ${ago}` : 'Not connected yet',
  }
}

/** "ATOM Printer · firmware 0.1.0" — whatever the device reported, or null. */
export function printerModelLine(printer: Pick<Printer, 'model' | 'firmware'>): string | null {
  const parts = [
    printer.model ?? null,
    printer.firmware ? `firmware ${printer.firmware}` : null,
  ].filter((part): part is string => Boolean(part))
  return parts.length ? parts.join(' · ') : null
}

/** Why queueing a print failed, in words a person can act on. */
export function printErrorMessage(error: unknown): string {
  if (error instanceof ApiError) {
    if (error.status === 404) {
      return 'That printer is no longer paired with your account. Pick another printer, or pair it again.'
    }
    if (error.status === 422) {
      // The server's message names the problem (most often a full queue: at most 20 waiting).
      return `The printer refused this job: ${error.message}`
    }
    if (error.status === 429) return 'Too many requests — wait a moment and try again.'
    if (error.status === 401) return 'Your session expired. Sign in again to print.'
    return error.message || 'Could not send the print. Please try again.'
  }
  if (error instanceof Error && error.message) return error.message
  return 'Could not send the print. Please try again.'
}

/** Why a card's print preview could not be made (422: too long for one strip — the server
 *  says how long; it never truncates). */
export function previewErrorMessage(error: unknown): string {
  if (error instanceof ApiError) {
    if (error.status === 422) return error.message
    if (error.status === 404) return 'This card can’t be printed.'
    if (error.status === 429) return 'Too many previews — wait a moment and try again.'
    if (error.status === 401) return 'Your session expired. Sign in again to print.'
  }
  return 'Could not prepare the print preview. Please try again.'
}

/** One generic answer for every unknown/expired/used code (the server doesn't say which). */
export const PAIRING_CODE_NOT_FOUND =
  'That code wasn’t found or has expired. Codes last about 10 minutes and work once. Get a ' +
  'fresh one from the printer — restart it (or wait: it prints a new code when the old one ' +
  'expires) — and enter the new code.'

/** Why a pairing preview/approval failed. */
export function pairingErrorMessage(error: unknown): string {
  if (error instanceof ApiError) {
    if (error.status === 404) return PAIRING_CODE_NOT_FOUND
    if (error.status === 422) return error.message
    if (error.status === 429) return 'Too many attempts — wait a minute and try again.'
    return error.message || 'Something went wrong. Please try again.'
  }
  return 'Something went wrong. Please try again.'
}

/** Why cancelling a job failed (409: the printer already claimed it). */
export function cancelErrorMessage(error: unknown): string {
  if (error instanceof ApiError && error.status === 409) {
    return 'Too late to cancel — the printer already picked that job up.'
  }
  return printErrorMessage(error)
}
