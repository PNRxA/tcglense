import { computed, ref, type Ref } from 'vue'

// Which of the user's paired devices a dialog sends to (the print dialogs, "Send to display"):
// the explicit choice, else the one remembered from last time, else the first. A remembered
// device that has since been unpaired is simply not in the list.
export function useDeviceChoice<Device extends { id: number }>(
  devices: Readonly<Ref<readonly Device[]>>,
  rememberedId: () => number | null,
) {
  const chosenId = ref<number | null>(null)
  const device = computed<Device | null>(() => {
    const list = devices.value
    return (
      list.find((d) => d.id === chosenId.value) ??
      list.find((d) => d.id === rememberedId()) ??
      list[0] ??
      null
    )
  })
  /** The choice as a `<Select>` value. */
  const selectedId = computed({
    get: () => (device.value ? String(device.value.id) : ''),
    set: (value: string) => {
      chosenId.value = Number(value) || null
    },
  })
  return { device, selectedId }
}
