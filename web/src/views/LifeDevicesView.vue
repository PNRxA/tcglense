<script setup lang="ts">
import { Dices } from '@lucide/vue'
import DevicesPage from '@/components/devices/DevicesPage.vue'
import LifeDeviceCard from '@/components/lifeDevices/LifeDeviceCard.vue'
import LifeDevicePairingHelp from '@/components/lifeDevices/LifeDevicePairingHelp.vue'
import LifeDevicesDisabledNotice from '@/components/lifeDevices/LifeDevicesDisabledNotice.vue'
import { useLifeDevices } from '@/composables/lifeDeviceQueries'
import { useLifeVoicePrintEnabled } from '@/composables/usePublicConfig'
import { MAX_LIFE_DEVICES } from '@/lib/api'
import { usePageMeta } from '@/lib/seo'

// `/life-devices` — the signed-in user's paired life-counter devices. App-only, so noindex.
usePageMeta({ title: 'Life-counter devices', canonicalPath: '/life-devices', noindex: true })

const { query, devices, lifeDevicesEnabled } = useLifeDevices({ poll: true })
const voicePrint = useLifeVoicePrintEnabled()
</script>

<template>
  <DevicesPage
    title="Life-counter devices"
    :icon="Dices"
    pair-to="/life-devices/pair"
    noun="life counter"
    noun-plural="life counters"
    :enabled="lifeDevicesEnabled"
    :query="query"
    :count="devices.length"
    :max="MAX_LIFE_DEVICES"
  >
    <template #intro>
      A table device with a knob that tracks life in your games: start or pick a game on it, turn
      the knob, and the app's life counter follows along.
      <template v-if="voicePrint">
        One with a microphone can also take a spoken print request. The voice clip goes to
        ElevenLabs to be written out, with the names of tokens that game's decks make. The request
        goes to Anthropic's Claude, along with that game's player names and decks and what it looks
        up, which can be your other decks. What is found prints on your printers after it's
        confirmed on the counter.
      </template>
    </template>
    <template #disabled><LifeDevicesDisabledNotice /></template>
    <template #help><LifeDevicePairingHelp /></template>
    <LifeDeviceCard v-for="device in devices" :key="device.id" :device="device" />
  </DevicesPage>
</template>
