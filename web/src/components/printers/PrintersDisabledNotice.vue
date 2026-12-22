<script setup lang="ts">
import { Printer } from '@lucide/vue'
import DevicesDisabledNotice from '@/components/devices/DevicesDisabledNotice.vue'

// Shown on the printer pages when the server runs without `PRINTERS_ENABLED`.
</script>

<template>
  <DevicesDisabledNotice :icon="Printer" kinds="Printers">
    Pairing a thermal printer needs the server's printer support switched on.
  </DevicesDisabledNotice>
</template>
