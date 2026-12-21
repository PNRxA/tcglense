import { computed } from 'vue'
import {
  approveLifeDevicePairing,
  listLifeDevices,
  previewLifeDevicePairing,
  renameLifeDevice,
  unpairLifeDevice,
  type LifeDevice,
  type LifeDeviceList,
} from '@/lib/api'
import { useAuthedQuery } from '@/lib/queries'
import { makePairedDeviceQueries } from '@/composables/pairedDeviceQueries'
import { useLifeDevicesEnabled } from '@/composables/usePublicConfig'

// ---------- Life-counter device query + mutation composables ----------
//
// The printers' twin (`printerQueries.ts`) over `/api/life-devices`: every read is gated by
// the session and by `life_devices_enabled` (with the feature off the routes don't exist), keys
// head-start with `life-devices` and carry `meta.authed` through `useAuthedQuery`.

const LIFE_DEVICES_KEY = ['life-devices'] as const

/**
 * The signed-in user's paired life counters. `poll` refreshes the online / last-seen state every
 * 30 s (the management page); otherwise the list changes only through this app's mutations.
 */
export function useLifeDevicesQuery(opts: { poll?: boolean } = {}) {
  const enabled = useLifeDevicesEnabled()
  const options = {
    queryKey: LIFE_DEVICES_KEY,
    queryFn: (token: string) => listLifeDevices(token),
    staleTime: 30_000,
    enabled,
    refetchInterval: opts.poll ? 30_000 : (false as const),
  }
  return useAuthedQuery<LifeDeviceList>(options)
}

/** The paired life counters as a list, plus whether the feature is on. */
export function useLifeDevices(opts: { poll?: boolean } = {}) {
  const lifeDevicesEnabled = useLifeDevicesEnabled()
  const query = useLifeDevicesQuery(opts)
  const devices = computed<LifeDevice[]>(() => query.data.value?.devices ?? [])
  return { query, devices, lifeDevicesEnabled }
}

const device = makePairedDeviceQueries<LifeDevice>({
  listKey: LIFE_DEVICES_KEY,
  pairingKey: 'life-device-pairing',
  useEnabled: useLifeDevicesEnabled,
  api: {
    previewPairing: previewLifeDevicePairing,
    approvePairing: approveLifeDevicePairing,
    rename: renameLifeDevice,
    unpair: unpairLifeDevice,
  },
})

/** The pairing, rename and unpair hooks every device kind shares. */
export const useLifeDevicePairingPreviewQuery = device.usePairingPreview
export const useApproveLifeDevicePairingMutation = device.useApprove
export const useRenameLifeDeviceMutation = device.useRename
export const useUnpairLifeDeviceMutation = device.useUnpair
