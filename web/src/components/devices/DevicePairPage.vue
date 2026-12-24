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
  <div class="mx-auto max-w-page px-4 pt-6 pb-10">
    <h1 class="flex items-center gap-2 text-2xl font-semibold tracking-tight md:text-3xl">
      <component :is="icon" class="size-7" /> Pair a {{ noun }}
    </h1>

    <div v-if="config.isPending.value" class="text-muted-foreground mt-8 flex gap-2 text-sm">
      <LoaderCircle class="size-4 animate-spin" /> Loading…
    </div>

    <div v-else-if="!enabled" class="mt-6 max-w-2xl"><slot name="disabled" /></div>

    <div v-else class="max-w-2xl">
      <DevicePairPanel :pairing="pairing" :noun="noun" :code-label="codeLabel">
        <template #warning><slot name="warning" /></template>
        <template #paired><slot name="paired" /></template>
        <template #help><slot name="help" /></template>
      </DevicePairPanel>
    </div>
  </div>
</template>
