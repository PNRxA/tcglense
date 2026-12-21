<script setup lang="ts">
import { Tablet } from '@lucide/vue'
import DevicesDisabledNotice from '@/components/devices/DevicesDisabledNotice.vue'

// Shown on the card-display pages when the server runs without `CARD_DISPLAYS_ENABLED`.
</script>

<template>
  <DevicesDisabledNotice :icon="Tablet" kinds="Card displays">
    Pairing an e-paper display needs the server's card-display support switched on.
  </DevicesDisabledNotice>
</template>
