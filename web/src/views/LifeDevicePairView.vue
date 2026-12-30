<script setup lang="ts">
import { Dices } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import { buttonVariants } from '@/components/ui/button'
import DevicePairPage from '@/components/devices/DevicePairPage.vue'
import LifeDevicePairingHelp from '@/components/lifeDevices/LifeDevicePairingHelp.vue'
import LifeDevicesDisabledNotice from '@/components/lifeDevices/LifeDevicesDisabledNotice.vue'
import { useLifeDevicePairing } from '@/composables/useLifeDevicePairing'
import { useLifeDevicesEnabled, useLifeVoicePrintEnabled } from '@/composables/usePublicConfig'
import { usePageMeta } from '@/lib/seo'

// `/life-devices/pair` — approve the code a life-counter device shows (its QR lands here with
// `?code=`; requiresAuth carries the full path + query through sign-in). App-only, so noindex.
usePageMeta({ title: 'Pair a life counter', canonicalPath: '/life-devices/pair', noindex: true })

const enabled = useLifeDevicesEnabled()
const voicePrint = useLifeVoicePrintEnabled()
const pairing = useLifeDevicePairing()
</script>

<template>
  <DevicePairPage
    :icon="Dices"
    :enabled="enabled"
    :pairing="pairing"
    noun="life counter"
    code-label="Code shown on your device"
  >
    <template #disabled><LifeDevicesDisabledNotice /></template>
    <template #warning>
      Approving lets that device list, start and read your life-counter games and change life totals
      in them<template v-if="voicePrint"
        >. It can also take a spoken print request. The voice clip goes to ElevenLabs to be written
        out, with the names of tokens that game's decks make. The request goes to Anthropic's
        Claude, along with that game's player names and decks and what it looks up, which can be
        your other decks, and counts towards your account's daily requests. What is found prints on
        your printers after it's confirmed on the counter. The device can't see your collection or
        account details, or print anything else.</template
      ><template v-else>
        — and nothing else: it can't see your collection, decks or account details.</template
      >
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
  </DevicePairPage>
</template>
