<script setup lang="ts">
import PageHeader from '@/components/PageHeader.vue'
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
  <div class="mx-auto max-w-page px-4 pt-6 pb-10">
    <PageHeader title="API &amp; apps"
      ><template v-if="deviceKinds.length">
        Manage your API keys, the apps connected to your account and your paired devices.
      </template>
      <template v-else
        >Manage your API keys and the apps connected to your account.</template
      ></PageHeader
    >

    <div class="grid grid-cols-1 gap-6 xl:grid-cols-2 xl:items-start">
      <ApiKeysManager />

      <!-- Renders nothing when the site has OAuth (connecting apps) switched off. The card
         owns the deep link `CONNECTED_APPS_PATH` (`/integrations#connected-apps` — the homepage
         AI-assistant row's target) and scrolls itself into view once its list has answered. -->
      <div class="min-w-0 empty:hidden">
        <ConnectedAppsManager />
      </div>

      <DeviceLinks v-if="deviceKinds.length" :kinds="deviceKinds" />
    </div>
  </div>
</template>
