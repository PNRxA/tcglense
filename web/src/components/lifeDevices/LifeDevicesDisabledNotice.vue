<script setup lang="ts">
import { Dices } from '@lucide/vue'

// Shown on the life-device pages when the server runs without `LIFE_DEVICES_ENABLED`.
</script>

<template>
  <div class="text-muted-foreground rounded-lg border border-dashed p-8 text-center text-sm">
    <Dices class="mx-auto mb-2 size-6 opacity-60" />
    <p class="text-foreground font-medium">Life-counter devices aren't enabled on this server.</p>
    <p class="mt-1">
      Pairing a table life counter needs the server's device support switched on. If you run this
      server, see the self-hosting docs.
    </p>
  </div>
</template>
