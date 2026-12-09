<script setup lang="ts">
import ApiKeysManager from '@/components/account/ApiKeysManager.vue'
import ConnectedAppsManager from '@/components/account/ConnectedAppsManager.vue'
import { usePageMeta } from '@/lib/seo'

// The account's programmatic access, split off the profile page: personal API keys, then the
// OAuth-connected apps and AI assistants (with the MCP server URL when the site serves one).
usePageMeta({ title: 'API & apps', canonicalPath: '/integrations', noindex: true })
</script>

<template>
  <div class="mx-auto max-w-2xl px-4 py-12">
    <div class="mb-8">
      <h1 class="text-3xl font-semibold tracking-tight">API &amp; apps</h1>
      <p class="text-muted-foreground mt-2">
        Manage your API keys and the apps connected to your account.
      </p>
    </div>

    <ApiKeysManager />

    <!-- Renders nothing when the site has OAuth (connecting apps) switched off. The card
         owns the deep link `CONNECTED_APPS_PATH` (`/integrations#connected-apps` — the homepage
         AI-assistant row's target) and scrolls itself into view once its list has answered. -->
    <div class="mt-6 empty:hidden">
      <ConnectedAppsManager />
    </div>
  </div>
</template>
