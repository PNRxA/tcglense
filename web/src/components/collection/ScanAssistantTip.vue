<script setup lang="ts">
import { computed } from 'vue'
import AssistantAddCard from '@/components/assistant/AssistantAddCard.vue'
import { useOAuthGrantsQuery } from '@/composables/useOAuthGrants'
import { CONNECTED_APPS_PATH } from '@/lib/oauthConsent'
import { useScanPreferencesStore } from '@/stores/scanPreferences'

// The signed-in scan page's pointer to the assistant route. Its own component so the grants are
// read only where the tip can show (the workspace mounts it when MCP is on). It waits for that
// answer rather than swapping "connect" for "connected" on screen; a failed read says "connect".
const prefs = useScanPreferencesStore()
const grants = useOAuthGrantsQuery()
// Only a grant that can add cards counts: an API app or a read-only assistant can't.
const connected = computed(
  () =>
    grants.data.value?.data.some(
      (grant) => grant.resource_kind === 'mcp' && grant.scope.split(' ').includes('write'),
    ) ?? false,
)
</script>

<template>
  <AssistantAddCard
    v-if="!grants.isPending.value"
    :connected="connected"
    :to="CONNECTED_APPS_PATH"
    :link-label="connected ? 'Manage connected apps' : 'Connect an assistant'"
    dismissible
    @dismiss="prefs.dismissAssistantTip"
  />
</template>
