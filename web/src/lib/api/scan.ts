import { request } from './client'
import type { ScanResponse } from './generated'

// ---------- Visual card scanner (authed) ----------
//
// Identify a photographed card from its client-computed 256-bit perceptual hashes. Only
// those and the set line as read are sent — never the image — so the photo never leaves the
// device (see `lib/scan/phash.ts`). The wire types are generated from the Rust DTOs.

export type { ScanMatch, ScanResponse } from './generated'

/** The stable `ApiError.code` of a scan on an instance with no fingerprint index. */
export const SCANNER_UNAVAILABLE = 'scanner_unavailable'

/** A scan is a few hundred bytes each way; a stalled one must not hold the scanner. */
const SCAN_TIMEOUT_MS = 15_000

export interface ScanCardOptions {
  /** How many ranked matches to request; omit for the server default. */
  topK?: number
  /** Plain hashes of the card: each match then carries a `printing_distance`, which orders a
   * card's printings better than `distance` does while the picture is clear. */
  printingFingerprints?: Uint8Array[]
  /** The set line as read off the card. Sent only as a pair: the server uses it to keep the
   * printing it names in the answer when that printing looks like the scan but ranked past
   * `topK` (so the answer may be one longer). */
  setCode?: string
  collectorNumber?: string
}

/**
 * Identify a card from its fingerprint variants (the deskewed crop plus a few small
 * geometric corrections; the server scores each card on the mean of its four closest). Returns the ranked
 * matches, nearest first (`distance` = Hamming distance; smaller is closer). An empty
 * `data` means nothing was within the confidence radius (card not recognised); a `404` with
 * code {@link SCANNER_UNAVAILABLE} means this instance has no fingerprint index yet.
 */
export function scanCard(
  token: string,
  game: string,
  fingerprints: Uint8Array[],
  { topK, printingFingerprints, setCode, collectorNumber }: ScanCardOptions = {},
): Promise<ScanResponse> {
  const body: {
    fingerprints: number[][]
    printing_fingerprints?: number[][]
    top_k?: number
    set_code?: string
    collector_number?: string
  } = { fingerprints: fingerprints.map((f) => Array.from(f)) }
  if (topK !== undefined) body.top_k = topK
  if (printingFingerprints?.length) {
    body.printing_fingerprints = printingFingerprints.map((f) => Array.from(f))
  }
  if (setCode && collectorNumber) {
    body.set_code = setCode
    body.collector_number = collectorNumber
  }
  return request<ScanResponse>(`/api/games/${encodeURIComponent(game)}/scan`, {
    method: 'POST',
    body,
    token,
    timeoutMs: SCAN_TIMEOUT_MS,
  })
}
