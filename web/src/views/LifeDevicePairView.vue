<script setup lang="ts">
import { Dices, LoaderCircle } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import { buttonVariants } from '@/components/ui/button'
import DevicePairPanel from '@/components/devices/DevicePairPanel.vue'
import LifeDevicePairingHelp from '@/components/lifeDevices/LifeDevicePairingHelp.vue'
import LifeDevicesDisabledNotice from '@/components/lifeDevices/LifeDevicesDisabledNotice.vue'
import { useLifeDevicePairing } from '@/composables/useLifeDevicePairing'
import { useLifeDevicesEnabled, usePublicConfigQuery } from '@/composables/usePublicConfig'
import { usePageMeta } from '@/lib/seo'

// `/life-devices/pair` — approve the code a life-counter device shows (its QR lands here with
// `?code=`; requiresAuth carries the full path + query through sign-in). App-only, so noindex.
usePageMeta({ title: 'Pair a life counter', canonicalPath: '/life-devices/pair', noindex: true })

const config = usePublicConfigQuery()
const lifeDevicesEnabled = useLifeDevicesEnabled()
const pairing = useLifeDevicePairing()
</script>

<template>
  <div class="mx-auto max-w-xl px-4 py-12">
    <h1 class="flex items-center gap-2 text-3xl font-semibold tracking-tight">
      <Dices class="size-7" /> Pair a life counter
    </h1>

    <div v-if="config.isPending.value" class="text-muted-foreground mt-8 flex gap-2 text-sm">
      <LoaderCircle class="size-4 animate-spin" /> Loading…
    </div>

    <LifeDevicesDisabledNotice v-else-if="!lifeDevicesEnabled" class="mt-8" />

    <DevicePairPanel
      v-else
      :pairing="pairing"
      noun="life counter"
      code-label="Code shown on your device"
    >
      <template #warning>
        Approving lets that device list, start and read your life-counter games and change life
        totals in them — and nothing else: it can't see your collection, decks or account details.
        If someone sent you this link or code, or you didn't just switch on a device, don't approve
        it.
      </template>
      <template #paired>
        <p class="text-muted-foreground text-sm">
          The device picks up its credential within a few seconds. Then pick or start a game on it;
          the life counter here follows along.
        </p>
        <RouterLink to="/life-devices" :class="buttonVariants()">Manage devices</RouterLink>
      </template>
      <template #help><LifeDevicePairingHelp /></template>
    </DevicePairPanel>
  </div>
</template>
