import { scanCard, type ScanCardOptions, type ScanResponse } from '@/lib/api'
import { useAuthedMutation } from '@/lib/queries'

// Imperative visual-scan lookup for the scanner loop. It's an authed action (not
// declarative, cacheable server state), so it goes through `useAuthedMutation` — which
// routes the call through the auth store's `authFetch` (token restore/refresh + one
// 401 retry) — and is driven with `mutateAsync` from `useScanSession`.

export interface ScanVars extends ScanCardOptions {
  game: string
  /** The 32-byte perceptual hashes of the cropped card (base crop + geometric variants). */
  fingerprints: Uint8Array[]
}

/** A mutation that identifies a scanned card from its fingerprint variants. */
export function useScanMutation() {
  return useAuthedMutation<ScanResponse, ScanVars>({
    mutationFn: (token, { game, fingerprints, ...options }) =>
      scanCard(token, game, fingerprints, options),
  })
}
