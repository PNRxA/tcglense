<script setup lang="ts">
import { Printer } from '@lucide/vue'

// Shown on the printer pages when the server runs without `PRINTERS_ENABLED`.
</script>

<template>
  <div class="text-muted-foreground rounded-lg border border-dashed p-8 text-center text-sm">
    <Printer class="mx-auto mb-2 size-6 opacity-60" />
    <p class="text-foreground font-medium">Printers aren't enabled on this server.</p>
    <p class="mt-1">
      Pairing a thermal printer needs the server's printer support switched on. If you run this
      server, see the self-hosting docs.
    </p>
  </div>
</template>
