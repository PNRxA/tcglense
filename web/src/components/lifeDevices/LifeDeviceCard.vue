<script setup lang="ts">
import { computed } from 'vue'
import DeviceCard from '@/components/devices/DeviceCard.vue'
import {
  useRenameLifeDeviceMutation,
  useUnpairLifeDeviceMutation,
} from '@/composables/lifeDeviceQueries'
import type { LifeDevice } from '@/lib/api'
import { devicePresence } from '@/lib/devices'

// One paired life counter on `/life-devices`: the shared device card (rename, unpair).
const props = defineProps<{ device: LifeDevice }>()

const presence = computed(() => devicePresence(props.device))
const rename = useRenameLifeDeviceMutation()
const unpair = useUnpairLifeDeviceMutation()
</script>

<template>
  <DeviceCard
    :device="device"
    noun="life counter"
    :chip="presence"
    :detail="presence.detail"
    :rename="rename"
    rename-note="The name shows on this page."
    :unpair="unpair"
    unpair-note="It loses access to your games immediately; the games themselves are kept."
  />
</template>
