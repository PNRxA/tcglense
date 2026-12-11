<script setup lang="ts">
import { Bot } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import { useMcpEnabled } from '@/composables/usePublicConfig'
import { CONNECTED_APPS_PATH } from '@/lib/oauthConsent'

// How to play against your AI assistant: it joins this room over MCP and takes a seat of its
// own (`join_play_room`), so the only thing to tell the player is what to ask it. Shown only
// where the deployment serves MCP — elsewhere there is nothing to connect.
defineProps<{ code: string }>()

const mcpEnabled = useMcpEnabled()
</script>

<template>
  <div v-if="mcpEnabled" class="bg-card rounded-xl border p-4 text-sm">
    <p class="flex items-center gap-2 font-medium">
      <Bot class="text-info size-4" aria-hidden="true" /> Play against your AI assistant
    </p>
    <p class="text-muted-foreground mt-1">
      Connect your assistant to TCGLense, then ask it to join room
      <span class="text-foreground font-mono font-medium">{{ code }}</span> and pick a deck. It
      takes a seat of its own, and the table shows it only what that seat may see. While the game is
      on it can't read your deck loaded here either — leaving the lobby doesn't change that (a
      precon is public, so it is only asked not to look; a table idle for 12 hours releases it).
    </p>
    <RouterLink
      :to="CONNECTED_APPS_PATH"
      class="text-primary mt-2 inline-block underline-offset-4 hover:underline"
    >
      Connect an assistant
    </RouterLink>
  </div>
</template>
