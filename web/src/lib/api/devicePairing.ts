import { request } from './client'
import type { PairingPreview } from './generated'

// ---------- Paired devices: the shared pairing calls ----------
//
// Every paired-device kind (a thermal printer at `/api/printers`, a life counter at
// `/api/life-devices`) pairs the same way: the device shows an 8-character code, the signed-in
// user previews and approves it. Same shapes and refusals; only the base path differs, so
// each kind's client builds its two pairing calls here. A code only ever matches on its own
// kind's routes (another kind's code is the generic 404).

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

/** The two pairing calls of one device kind, rooted at its base path. */
export interface DevicePairingApi<Device> {
  /** What a pairing code would pair (generic 404 when unknown / expired / used / other kind). */
  previewPairing(token: string, code: string): Promise<PairingPreview>
  /** Approve a pairing code under a name; resolves to the new device. */
  approvePairing(token: string, code: string, name: string): Promise<Device>
}

export function makeDevicePairingApi<Device>(base: string): DevicePairingApi<Device> {
  return {
    previewPairing: (token, code) =>
      request<PairingPreview>(`${base}/pairing/preview`, {
        method: 'POST',
        token,
        body: { code },
      }),
    approvePairing: (token, code, name) =>
      request<Device>(`${base}/pairing/approve`, {
        method: 'POST',
        token,
        body: { code, name },
      }),
  }
}
