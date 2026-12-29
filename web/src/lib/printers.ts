import { ApiError, type PrintJobStatus } from '@/lib/api'
import { capitalize } from '@/lib/structuredData'
import { devicePairingErrorMessage } from '@/lib/devicePairing'
import { MUTED_CHIP, type StatusChip } from '@/lib/devices'

// Presentation rules for the thermal-printer pages — pure, so they're unit-tested apart from
// the views: job-status chips (design tokens only) and the readable messages for the API's
// refusals. What every paired-device kind words alike (last seen, model line) is `lib/devices.ts`.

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

/** Why the print assistant didn't answer (or didn't catch a spoken request). */
export function assistErrorMessage(error: unknown): string {
  if (error instanceof ApiError) {
    if (error.status === 401) return 'Your session expired. Sign in again to ask.'
    if (error.status === 404) return 'That game no longer exists. Close this and open it again.'
    if (error.status === 408) return 'That took too long. Please try again.'
    // The server's own words: a spent allowance says so and when it comes back, a clip it
    // couldn't hear says what to do.
    if ([413, 415, 422, 429, 503].includes(error.status)) {
      const message = capitalize(error.message)
      return /[.!?]$/.test(message) ? message : `${message}.`
    }
  }
  return 'Could not reach the assistant. Check your connection and try again.'
}

/** Whether a failed print request may still have reached the queue (no answer, or a broken
 *  one), so sending it again could print it twice. */
export function printMayHaveQueued(error: unknown): boolean {
  if (!(error instanceof ApiError)) return true
  return error.status === 408 || (error.status >= 500 && error.status !== 503)
}

/** One generic answer for every unknown/expired/used code (the server doesn't say which). */
export const PAIRING_CODE_NOT_FOUND =
  'That code wasn’t found or has expired. Codes last about 10 minutes and work once. Get a ' +
  'fresh one from the printer — restart it (or wait: it prints a new code when the old one ' +
  'expires) — and enter the new code.'

/** Why a printer pairing preview/approval failed (the shared wording, the printer's 404). */
export function pairingErrorMessage(error: unknown): string {
  return devicePairingErrorMessage(error, PAIRING_CODE_NOT_FOUND)
}

/** Why cancelling a job failed (409: the printer already claimed it). */
export function cancelErrorMessage(error: unknown): string {
  if (error instanceof ApiError && error.status === 409) {
    return 'Too late to cancel — the printer already picked that job up.'
  }
  return printErrorMessage(error)
}
