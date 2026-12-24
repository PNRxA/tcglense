<script setup lang="ts">
import ApiKeysManager from '@/components/account/ApiKeysManager.vue'
import ConnectedAppsManager from '@/components/account/ConnectedAppsManager.vue'
import DeviceLinks from '@/components/account/DeviceLinks.vue'
import { useDeviceKinds } from '@/composables/useDeviceKinds'
import { usePageMeta } from '@/lib/seo'

// Everything that connects to the account, split off the profile page: personal API keys, then
// the OAuth-connected apps and AI assistants (with the MCP server URL when the site serves one),
// then links to the paired-device pages of the kinds the site runs.
usePageMeta({ title: 'API & apps', canonicalPath: '/integrations', noindex: true })

const deviceKinds = useDeviceKinds()
</script>

<template>
  <div class="mx-auto max-w-2xl px-4 py-12">
    <div class="mb-8">
      <h1 class="text-3xl font-semibold tracking-tight">API &amp; apps</h1>
      <p class="text-muted-foreground mt-2">
        <template v-if="deviceKinds.length">
          Manage your API keys, the apps connected to your account and your paired devices.
        </template>
        <template v-else>Manage your API keys and the apps connected to your account.</template>
      </p>
    </div>

    <ApiKeysManager />

    <!-- Renders nothing when the site has OAuth (connecting apps) switched off. The card
         owns the deep link `CONNECTED_APPS_PATH` (`/integrations#connected-apps` — the homepage
         AI-assistant row's target) and scrolls itself into view once its list has answered. -->
    <div class="mt-6 empty:hidden">
      <ConnectedAppsManager />
    </div>

    <DeviceLinks v-if="deviceKinds.length" :kinds="deviceKinds" class="mt-6" />
  </div>
</template>
