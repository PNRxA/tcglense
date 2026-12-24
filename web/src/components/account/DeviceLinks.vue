<script setup lang="ts">
import { ChevronRight, MonitorSmartphone } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import type { DeviceKindLink } from '@/composables/useDeviceKinds'

// The API & apps page's "Devices" card: one row per paired-device kind the server runs, each
// linking to that kind's own page (pairing, renaming and unpairing live there). The page leaves
// the card out when there are no kinds.
defineProps<{ kinds: DeviceKindLink[] }>()
</script>

<template>
  <Card data-test="devices">
    <CardHeader>
      <CardTitle class="flex items-center gap-2 text-xl">
        <MonitorSmartphone class="size-5" />
        Devices
      </CardTitle>
      <CardDescription class="mt-1"
        >Pair and manage devices that work with TCGLense.</CardDescription
      >
    </CardHeader>

    <CardContent>
      <ul class="divide-border divide-y">
        <li v-for="kind in kinds" :key="kind.to" class="py-1 first:pt-0 last:pb-0">
          <RouterLink
            :to="kind.to"
            class="hover:bg-accent/40 focus-visible:ring-ring -mx-2 flex items-center gap-3 rounded-lg px-2 py-2.5 transition-colors outline-none focus-visible:ring-2"
          >
            <span class="bg-muted grid size-10 shrink-0 place-items-center rounded-lg">
              <component :is="kind.icon" class="size-5" aria-hidden="true" />
            </span>
            <span class="min-w-0 flex-1">
              <span class="block text-sm font-medium">{{ kind.name }}</span>
              <span class="text-muted-foreground block text-sm">{{ kind.description }}</span>
            </span>
            <ChevronRight class="text-muted-foreground size-4 shrink-0" aria-hidden="true" />
          </RouterLink>
        </li>
      </ul>
    </CardContent>
  </Card>
</template>
