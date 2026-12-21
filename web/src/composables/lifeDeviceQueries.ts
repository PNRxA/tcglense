import { computed, toValue, type MaybeRefOrGetter } from 'vue'
import { useQueryClient } from '@tanstack/vue-query'
import {
  approveLifeDevicePairing,
  listLifeDevices,
  previewLifeDevicePairing,
  renameLifeDevice,
  unpairLifeDevice,
  type LifeDevice,
  type LifeDeviceList,
  type PairingPreview,
} from '@/lib/api'
import { useAuthedMutation, useAuthedQuery } from '@/lib/queries'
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

/** What a life counter's pairing code would pair; a query keyed by the code (see the printer's). */
export function useLifeDevicePairingPreviewQuery(
  code: MaybeRefOrGetter<string>,
  enabled: MaybeRefOrGetter<boolean>,
) {
  const lifeDevicesEnabled = useLifeDevicesEnabled()
  const options = {
    queryKey: ['life-device-pairing', code] as const,
    queryFn: (token: string) => previewLifeDevicePairing(token, toValue(code)),
    staleTime: 0,
    gcTime: 0,
    retry: false,
    refetchOnWindowFocus: false,
    enabled: computed(() => lifeDevicesEnabled.value && toValue(enabled)),
  }
  return useAuthedQuery<PairingPreview>(options)
}

export interface ApproveLifeDevicePairingVars {
  code: string
  name: string
}

export function useApproveLifeDevicePairingMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: ApproveLifeDevicePairingVars) =>
      approveLifeDevicePairing(token, vars.code, vars.name),
    onSettled: () => qc.invalidateQueries({ queryKey: LIFE_DEVICES_KEY }),
  }
  return useAuthedMutation<LifeDevice, ApproveLifeDevicePairingVars>(options)
}

export interface RenameLifeDeviceVars {
  id: number
  name: string
}

export function useRenameLifeDeviceMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, vars: RenameLifeDeviceVars) =>
      renameLifeDevice(token, vars.id, vars.name),
    onSettled: () => qc.invalidateQueries({ queryKey: LIFE_DEVICES_KEY, exact: true }),
  }
  return useAuthedMutation<LifeDevice, RenameLifeDeviceVars>(options)
}

export function useUnpairLifeDeviceMutation() {
  const qc = useQueryClient()
  const options = {
    mutationFn: (token: string, id: number) => unpairLifeDevice(token, id),
    onSettled: () => qc.invalidateQueries({ queryKey: LIFE_DEVICES_KEY, exact: true }),
  }
  return useAuthedMutation<void, number>(options)
}
