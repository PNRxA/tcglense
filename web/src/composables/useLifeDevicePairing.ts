import type { LifeDevice } from '@/lib/api'
import {
  useApproveLifeDevicePairingMutation,
  useLifeDevicePairingPreviewQuery,
} from '@/composables/lifeDeviceQueries'
import { useDevicePairing } from '@/composables/useDevicePairing'
import { LIFE_DEVICE_PAIRING_CODE_NOT_FOUND } from '@/lib/devicePairing'

/** Default name offered for a new life counter. */
export const DEFAULT_LIFE_DEVICE_NAME = 'Life counter'

// The engine of `/life-devices/pair`: the shared device pairing engine over the life counter's
// calls.
export function useLifeDevicePairing() {
  return useDevicePairing<LifeDevice>({
    defaultName: DEFAULT_LIFE_DEVICE_NAME,
    notFoundMessage: LIFE_DEVICE_PAIRING_CODE_NOT_FOUND,
    usePreview: useLifeDevicePairingPreviewQuery,
    useApprove: useApproveLifeDevicePairingMutation,
  })
}
