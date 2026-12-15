<script setup lang="ts">
import { computed, ref } from 'vue'
import { Bot, Loader2, Swords } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import { Button } from '@/components/ui/button'
import CopyTextButton from '@/components/tools/CopyTextButton.vue'
import { useDraftPlayRoom } from '@/composables/useDraftPlayRoom'
import { useMcpEnabled } from '@/composables/usePublicConfig'
import type { DraftBotSeat } from '@/lib/api'
import { assistantDraftSentence } from '@/lib/draft'
import { CONNECTED_APPS_PATH } from '@/lib/oauthConsent'

// "Play against the bots". There is no server-side play bot: the opponent at the table is the
// user's own AI assistant, which joins the room over MCP and sits down with a bot's drafted
// deck (`load_play_deck`'s `draft_id` + `draft_seat`). So this panel opens a two-seat room with
// your drafted deck at your seat — the saved deck if it has a main deck, else the auto-built 40
// (`useDraftPlayRoom`) — and tells you what to ask the assistant, or, on a deployment without
// MCP, says plainly that the room is still there for a friend.
const props = defineProps<{
  game: string
  draftId: number
  productName: string
  deckId: number | null
  bots: DraftBotSeat[]
}>()

const mcpEnabled = useMcpEnabled()
const botSeat = ref(props.bots[0]?.seat ?? 1)
const sentence = computed(() =>
  assistantDraftSentence({ draftId: props.draftId, botSeat: botSeat.value }),
)
const room = useDraftPlayRoom()

function play() {
  void room.open({
    game: props.game,
    draftId: props.draftId,
    deckId: props.deckId,
    productName: props.productName,
    botSeat: botSeat.value,
  })
}
</script>

<template>
  <section class="bg-card space-y-3 rounded-xl border p-4" aria-labelledby="draft-play-heading">
    <h2 id="draft-play-heading" class="flex items-center gap-2 text-sm font-medium">
      <Swords class="size-4" aria-hidden="true" /> Play your draft
    </h2>

    <label v-if="bots.length > 1" class="block space-y-1 text-sm">
      <span class="text-muted-foreground block text-xs">Opponent's deck</span>
      <select
        v-model.number="botSeat"
        class="bg-background focus-visible:ring-ring/50 w-full rounded-md border px-2 py-1.5 outline-none focus-visible:ring-2"
      >
        <option v-for="bot in bots" :key="bot.seat" :value="bot.seat">
          {{ bot.name }}{{ bot.deck?.colors.length ? ` (${bot.deck.colors.join('')})` : '' }}
        </option>
      </select>
    </label>

    <Button
      type="button"
      class="w-full"
      :disabled="room.busy.value"
      data-testid="draft-play-button"
      @click="play"
    >
      <Loader2 v-if="room.busy.value" class="size-4 animate-spin" aria-hidden="true" />
      <Swords v-else class="size-4" aria-hidden="true" />
      {{ room.busy.value ? 'Opening a room…' : 'Play against the bots' }}
    </Button>
    <p v-if="deckId === null" class="text-muted-foreground text-xs">
      Opens a two-player table with your auto-built 40 at your seat. Save the draft as a deck to
      play your own build instead.
    </p>
    <p v-else class="text-muted-foreground text-xs">
      Opens a two-player table with your saved deck at your seat — or, if it has no main deck yet
      (saved without the auto-build), your auto-built 40.
    </p>
    <div v-if="room.error.value" class="text-destructive space-y-1 text-sm" role="alert">
      <p>{{ room.error.value }}</p>
      <RouterLink
        v-if="room.openedRoom.value"
        :to="room.openedRoom.value"
        class="text-primary underline-offset-4 hover:underline"
        >Go to the room anyway</RouterLink
      >
    </div>

    <div v-if="mcpEnabled" class="border-t pt-3 text-sm">
      <p class="flex items-center gap-2 font-medium">
        <Bot class="text-info size-4" aria-hidden="true" /> Your opponent: your AI assistant
      </p>
      <p class="text-muted-foreground mt-1">
        Connect your assistant to TCGLense, open the room, then ask it:
      </p>
      <div class="mt-2 flex items-start gap-2">
        <p
          class="bg-muted min-w-0 flex-1 rounded-md px-3 py-2 text-sm"
          data-testid="draft-assistant-sentence"
        >
          “{{ sentence }}”
        </p>
        <CopyTextButton :text="sentence" label="Copy what to ask your assistant" />
      </div>
      <p class="text-muted-foreground mt-1 text-xs">
        The lobby repeats this with the room's code filled in.
      </p>
      <RouterLink
        :to="CONNECTED_APPS_PATH"
        class="text-primary mt-1 inline-block text-xs underline-offset-4 hover:underline"
      >
        Connect an assistant
      </RouterLink>
    </div>
    <p v-else class="text-muted-foreground border-t pt-3 text-xs">
      An AI opponent needs the AI-assistant integration, which this site doesn't offer. The room
      still works with a friend: share its link from the lobby and they can load a deck of their
      own.
    </p>
  </section>
</template>
