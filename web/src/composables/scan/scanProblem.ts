import { ApiError, SCANNER_UNAVAILABLE } from '@/lib/api'

// Why a capture found no card — told apart because the way out differs: re-frame the card,
// wait for the connection, slow down, or stop trying the camera at all.

export type ScanProblemCode =
  /** The scan worked and nothing in the catalog looks like it. */
  | 'unrecognized'
  /** The request never got an answer (offline, timed out). */
  | 'offline'
  /** The server failed. */
  | 'server'
  /** Too many scans in a short time. */
  | 'rate_limited'
  /** This instance has no fingerprint index, so no card can be recognised by camera. */
  | 'unavailable'
  /** Hands-free only: a read too close to call, held back while another card is on screen. */
  | 'uncertain'

/** Classify a failed scan request. */
export function scanProblemFor(error: unknown): ScanProblemCode {
  if (!(error instanceof ApiError) || error.status === 408) return 'offline'
  if (error.status === 429) return 'rate_limited'
  // The code is the contract; an older API answers the same case with a bare 404.
  if (error.code === SCANNER_UNAVAILABLE || error.status === 404) return 'unavailable'
  return 'server'
}

/** One sentence for the status line, and the longer notice in the review column. */
export const SCAN_PROBLEM_COPY: Record<ScanProblemCode, { hint: string; notice: string }> = {
  unrecognized: {
    hint: "That card wasn't recognised. Try again or add it by name.",
    notice:
      "That card wasn't recognised. Keep it flat, fill the guide, and use a contrasting background — or add it by name below.",
  },
  offline: {
    hint: "Couldn't reach the server. Check your connection, then scan again.",
    notice:
      "The scan couldn't reach the server, so that card wasn't checked. Check your connection, then scan it again.",
  },
  server: {
    hint: 'The server had a problem. Scan that card again in a moment.',
    notice:
      "The server had a problem, so that card wasn't checked. Scan it again in a moment, or add it by name below.",
  },
  rate_limited: {
    hint: 'Too many scans at once. Wait a minute, then scan again.',
    notice:
      "Too many scans at once, so that card wasn't checked. Wait a minute, then scan it again.",
  },
  uncertain: {
    hint: 'Not sure about that last card. Add or discard the one on screen to check it, or tap Scan.',
    notice:
      "Not sure about that last card, so it wasn't counted. Add or discard the card below to check it next, or tap Scan to try it again.",
  },
  unavailable: {
    hint: "Card scanning isn't available here right now. Add cards by name instead.",
    notice:
      "Card scanning isn't available on this server right now, so the camera can't recognise any card. Add cards by name below instead.",
  },
}

/** The status line hands-free. The camera counts a card it has read as done even when no match
 * came back, so holding it there does nothing: it has to be lifted and shown again, or tapped. */
const HANDS_FREE_HINT: Partial<Record<ScanProblemCode, string>> = {
  unrecognized: "That card wasn't recognised. Lift it and show it again, or tap Scan.",
  offline: "Couldn't reach the server. Check your connection, then tap Scan for that card.",
  server: 'The server had a problem. Tap Scan in a moment to try that card again.',
  rate_limited: 'Too many scans at once. Wait a minute, then tap Scan for that card.',
}

/** A held read is only checked next while its card is still under the camera. */
export function heldReadCopy(inView: boolean): { hint: string; notice: string } {
  if (inView) return SCAN_PROBLEM_COPY.uncertain
  return {
    hint: 'Not sure about that last card, so it was not counted. Add or discard the one on screen, then show it again.',
    notice:
      "Not sure about that last card, so it wasn't counted. Add or discard the card below, then show that card again.",
  }
}

export function scanProblemHint(code: ScanProblemCode, handsFree: boolean): string {
  return (handsFree && HANDS_FREE_HINT[code]) || SCAN_PROBLEM_COPY[code].hint
}
