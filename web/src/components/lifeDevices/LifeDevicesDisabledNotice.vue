<script setup lang="ts">
import { Dices } from '@lucide/vue'
import DevicesDisabledNotice from '@/components/devices/DevicesDisabledNotice.vue'

// Shown on the life-device pages when the server runs without `LIFE_DEVICES_ENABLED`.
</script>

<template>
  <DevicesDisabledNotice :icon="Dices" kinds="Life-counter devices">
    Pairing a table life counter needs the server's device support switched on.
  </DevicesDisabledNotice>
</template>
