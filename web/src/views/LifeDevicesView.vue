<script setup lang="ts">
import { computed } from 'vue'
import { Dices, Plus } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import { buttonVariants } from '@/components/ui/button'
import { Skeleton } from '@/components/ui/skeleton'
import StaleNotice from '@/components/cards/StaleNotice.vue'
import LifeDeviceCard from '@/components/lifeDevices/LifeDeviceCard.vue'
import LifeDevicePairingHelp from '@/components/lifeDevices/LifeDevicePairingHelp.vue'
import LifeDevicesDisabledNotice from '@/components/lifeDevices/LifeDevicesDisabledNotice.vue'
import { useLifeDevices } from '@/composables/lifeDeviceQueries'
import { usePublicConfigQuery } from '@/composables/usePublicConfig'
import { MAX_LIFE_DEVICES } from '@/lib/api'
import { usePageMeta } from '@/lib/seo'

// `/life-devices` — the signed-in user's paired life-counter devices. App-only, so noindex.
usePageMeta({ title: 'Life-counter devices', canonicalPath: '/life-devices', noindex: true })

const config = usePublicConfigQuery()
const { query, devices, lifeDevicesEnabled } = useLifeDevices({ poll: true })
const atLimit = computed(() => devices.value.length >= MAX_LIFE_DEVICES)
</script>

<template>
  <div class="mx-auto max-w-2xl px-4 py-12">
    <div class="mb-8 flex flex-wrap items-end justify-between gap-4">
      <div>
        <h1 class="flex items-center gap-2 text-3xl font-semibold tracking-tight">
          <Dices class="size-7" /> Life-counter devices
        </h1>
        <p class="text-muted-foreground mt-2">
          A table device with a knob that tracks life in your games: start or pick a game on it,
          turn the knob, and the app's life counter follows along.
        </p>
      </div>
      <RouterLink
        v-if="lifeDevicesEnabled && !atLimit"
        to="/life-devices/pair"
        :class="buttonVariants({ variant: 'outline', size: 'sm' })"
      >
        <Plus class="size-4" /> Pair a life counter
      </RouterLink>
    </div>

    <div v-if="config.isPending.value" class="grid gap-3">
      <Skeleton class="h-24 w-full rounded-xl" />
    </div>

    <LifeDevicesDisabledNotice v-else-if="!lifeDevicesEnabled" />

    <div v-else class="grid gap-6">
      <StaleNotice
        v-if="query.isRefetchError.value"
        label="Couldn't refresh — showing your last loaded devices."
      />

      <div v-if="query.isPending.value" class="grid gap-3">
        <Skeleton v-for="n in 2" :key="n" class="h-24 w-full rounded-xl" />
      </div>

      <p
        v-else-if="query.isLoadingError.value"
        class="text-destructive rounded-lg border p-4 text-sm"
      >
        Could not load your devices. Please try again.
      </p>

      <div v-else-if="devices.length === 0" class="rounded-lg border border-dashed p-6 text-sm">
        <p class="font-medium">No life counters paired yet.</p>
        <p class="text-muted-foreground mt-1 mb-4">To pair one:</p>
        <LifeDevicePairingHelp />
      </div>

      <template v-else>
        <LifeDeviceCard v-for="device in devices" :key="device.id" :device="device" />
        <p v-if="atLimit" class="text-muted-foreground text-sm">
          You've paired the most life counters an account can have ({{ MAX_LIFE_DEVICES }}). Unpair
          one to add another.
        </p>
        <details class="text-sm">
          <summary class="cursor-pointer font-medium">How to pair another life counter</summary>
          <div class="mt-3"><LifeDevicePairingHelp /></div>
        </details>
      </template>
    </div>
  </div>
</template>
