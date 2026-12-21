import type { LifeDevice } from '@/lib/api'
import {
  useApproveLifeDevicePairingMutation,
  useLifeDevicePairingPreviewQuery,
} from '@/composables/lifeDeviceQueries'
import { useDevicePairing } from '@/composables/useDevicePairing'

/** Default name offered for a new life counter. */
export const DEFAULT_LIFE_DEVICE_NAME = 'Life counter'

// The engine of `/life-devices/pair`: the shared device pairing engine over the life counter's
// calls.
export function useLifeDevicePairing() {
  return useDevicePairing<LifeDevice>({
    defaultName: DEFAULT_LIFE_DEVICE_NAME,
    usePreview: useLifeDevicePairingPreviewQuery,
    useApprove: useApproveLifeDevicePairingMutation,
  })
}
