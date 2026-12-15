<script setup lang="ts">
import { computed } from 'vue'
import { Bot } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import CopyTextButton from '@/components/tools/CopyTextButton.vue'
import { useMcpEnabled } from '@/composables/usePublicConfig'
import { assistantDraftSentence, type DraftContext } from '@/lib/draft'
import { CONNECTED_APPS_PATH } from '@/lib/oauthConsent'

// How to play against your AI assistant: it joins this room over MCP and takes a seat of its
// own (`join_play_room`), so the only thing to tell the player is what to ask it. Shown only
// where the deployment serves MCP — elsewhere there is nothing to connect.
//
// A room opened from a finished draft ("Play against the bots") carries that draft in its URL,
// and then the hint is the exact sentence to give the assistant — join this room, load that
// bot's drafted deck (`load_play_deck`'s `draft_id` + `draft_seat`).
const props = defineProps<{ code: string; draft?: DraftContext | null }>()

const mcpEnabled = useMcpEnabled()
const sentence = computed(() =>
  props.draft
    ? assistantDraftSentence({
        code: props.code,
        draftId: props.draft.draftId,
        botSeat: props.draft.botSeat,
      })
    : null,
)
</script>

<template>
  <div v-if="mcpEnabled" class="bg-card rounded-xl border p-4 text-sm">
    <p class="flex items-center gap-2 font-medium">
      <Bot class="text-info size-4" aria-hidden="true" /> Play against your AI assistant
    </p>
    <template v-if="sentence">
      <p class="text-muted-foreground mt-1">Connect your assistant to TCGLense, then ask it:</p>
      <div class="mt-2 flex items-start gap-2">
        <p
          class="bg-muted min-w-0 flex-1 rounded-md px-3 py-2"
          data-testid="play-assistant-sentence"
        >
          “{{ sentence }}”
        </p>
        <CopyTextButton :text="sentence" label="Copy what to ask your assistant" />
      </div>
    </template>
    <p class="text-muted-foreground mt-1">
      <template v-if="sentence">
        It takes a seat of its own with that bot's deck, and the table shows it only what that seat
        may see.
      </template>
      <template v-else
        >Connect your assistant to TCGLense, then ask it to join room
        <span class="text-foreground font-mono font-medium">{{ code }}</span> and pick a deck. It
        takes a seat of its own, and the table shows it only what that seat may see.</template
      >
      While the game is on it can't read your deck loaded here either — leaving the lobby doesn't
      change that (a precon is public, so it is only asked not to look; a table idle for 12 hours
      releases it).
    </p>
    <RouterLink
      :to="CONNECTED_APPS_PATH"
      class="text-primary mt-2 inline-block underline-offset-4 hover:underline"
    >
      Connect an assistant
    </RouterLink>
  </div>
</template>
