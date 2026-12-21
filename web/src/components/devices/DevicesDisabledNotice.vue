<script setup lang="ts">
import type { Component } from 'vue'

// Shown on a device kind's pages when the server runs without it. `kinds` is the plural with a
// capital ("Printers"), the slot what pairing one needs.
defineProps<{ icon: Component; kinds: string }>()
</script>

<template>
  <div class="text-muted-foreground rounded-lg border border-dashed p-8 text-center text-sm">
    <component :is="icon" class="mx-auto mb-2 size-6 opacity-60" />
    <p class="text-foreground font-medium">{{ kinds }} aren't enabled on this server.</p>
    <p class="mt-1"><slot /> If you run this server, see the self-hosting docs.</p>
  </div>
</template>
