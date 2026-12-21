import { request } from './client'
import { makeDevicePairingApi } from './devicePairing'
import type { LifeDeviceInfo, LifeDeviceList } from './generated'

// ---------- Life-counter devices (per-user) ----------
//
// A user pairs a physical life counter (a small table device with a knob) with their account
// by approving the code it shows (`/life-devices/pair`); the device then lists, starts, reads
// and changes the account's life-counter games on its own (its protocol is the firmware's,
// not the SPA's). The whole surface exists only when the server runs with
// `LIFE_DEVICES_ENABLED` (`life_devices_enabled` in `/api/config`; off = every route 404s).
// Session-only: listing, pairing, renaming and unpairing.

export type { LifeDeviceInfo, LifeDeviceList } from './generated'

/** The SPA's name for a paired life counter. */
export type LifeDevice = LifeDeviceInfo

/** Most life counters one account may pair (a further approval is a 422). */
export const MAX_LIFE_DEVICES = 12

const pairing = makeDevicePairingApi<LifeDevice>('/api/life-devices')

/** What a life counter's pairing code would pair (generic 404 when unknown / expired / used). */
export const previewLifeDevicePairing = pairing.previewPairing

/** Approve a life counter's pairing code under a name; resolves to the new device. */
export const approveLifeDevicePairing = pairing.approvePairing

/** The signed-in user's paired life counters, oldest first. */
export function listLifeDevices(token: string): Promise<LifeDeviceList> {
  return request<LifeDeviceList>('/api/life-devices', { token })
}

/** Rename a life counter. */
export function renameLifeDevice(token: string, id: number, name: string): Promise<LifeDevice> {
  return request<LifeDevice>(`/api/life-devices/${id}`, {
    method: 'PATCH',
    token,
    body: { name },
  })
}

/** Unpair a life counter: its credential dies at once. The account's games are untouched. */
export function unpairLifeDevice(token: string, id: number): Promise<void> {
  return request<void>(`/api/life-devices/${id}`, { method: 'DELETE', token })
}
