<script setup lang="ts">
import type { Component } from 'vue'
import { LoaderCircle } from '@lucide/vue'
import DevicePairPanel from '@/components/devices/DevicePairPanel.vue'
import type { DevicePairing } from '@/composables/useDevicePairing'
import { usePublicConfigQuery } from '@/composables/usePublicConfig'

// A `/<kind>/pair` page, shared by every paired-device kind: the heading, the config's loading
// state, the kind's "not enabled" notice, else the pairing panel. The words come in through
// slots: `disabled`, and the panel's `warning` / `paired` / `help`.
defineProps<{
  icon: Component
  /** The server serves this kind. */
  enabled: boolean
  pairing: DevicePairing<{ name: string }>
  /** "printer" / "life counter" / "card display". */
  noun: string
  codeLabel: string
}>()

const config = usePublicConfigQuery()
</script>

<template>
  <div class="mx-auto max-w-xl px-4 py-12">
    <h1 class="flex items-center gap-2 text-3xl font-semibold tracking-tight">
      <component :is="icon" class="size-7" /> Pair a {{ noun }}
    </h1>

    <div v-if="config.isPending.value" class="text-muted-foreground mt-8 flex gap-2 text-sm">
      <LoaderCircle class="size-4 animate-spin" /> Loading…
    </div>

    <div v-else-if="!enabled" class="mt-8"><slot name="disabled" /></div>

    <DevicePairPanel v-else :pairing="pairing" :noun="noun" :code-label="codeLabel">
      <template #warning><slot name="warning" /></template>
      <template #paired><slot name="paired" /></template>
      <template #help><slot name="help" /></template>
    </DevicePairPanel>
  </div>
</template>
