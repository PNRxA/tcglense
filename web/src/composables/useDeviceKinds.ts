import { computed, type Component } from 'vue'
import { Dices, Printer, Tablet } from '@lucide/vue'
import {
  useCardDisplaysEnabled,
  useLifeDevicesEnabled,
  usePrintersEnabled,
} from '@/composables/usePublicConfig'

/** A paired-device kind, as the API & apps page links it. */
export interface DeviceKindLink {
  /** Its management page. */
  to: string
  icon: Component
  name: string
  description: string
}

/**
 * The paired-device kinds this deployment serves, in display order. Each is opt-in per
 * deployment, so a kind whose flag is off (or whose config hasn't answered) is left out.
 */
export function useDeviceKinds() {
  const printers = usePrintersEnabled()
  const lifeDevices = useLifeDevicesEnabled()
  const cardDisplays = useCardDisplaysEnabled()

  return computed<DeviceKindLink[]>(() => {
    const kinds: DeviceKindLink[] = []
    if (printers.value) {
      kinds.push({
        to: '/printers',
        icon: Printer,
        name: 'Printers',
        description: 'Print cards, tokens and tabletop helpers on a thermal printer.',
      })
    }
    if (lifeDevices.value) {
      kinds.push({
        to: '/life-devices',
        icon: Dices,
        name: 'Life counters',
        description: 'Track life in your games from a device on the table.',
      })
    }
    if (cardDisplays.value) {
      kinds.push({
        to: '/card-displays',
        icon: Tablet,
        name: 'Card displays',
        description: 'Show a card on an e-paper display.',
      })
    }
    return kinds
  })
}
