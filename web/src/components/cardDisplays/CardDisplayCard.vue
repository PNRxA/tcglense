<script setup lang="ts">
import { computed } from 'vue'
import { LoaderCircle, TriangleAlert } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import { Button } from '@/components/ui/button'
import DisplayPreview from '@/components/cardDisplays/DisplayPreview.vue'
import DeviceCard from '@/components/devices/DeviceCard.vue'
import {
  useClearDisplayCardMutation,
  useRenameCardDisplayMutation,
  useSendDisplayCardMutation,
  useUnpairCardDisplayMutation,
} from '@/composables/cardDisplayQueries'
import { useNow } from '@/composables/useNow'
import type { CardDisplay } from '@/lib/api'
import {
  CARD_DISPLAY_CHIPS,
  cardDisplayStatus,
  displaySeenLine,
  displaySendErrorMessage,
  panelLine,
} from '@/lib/cardDisplays'
import { timeAgo } from '@/lib/devices'

// One paired display on `/card-displays`: the shared device card (rename, unpair) plus its
// current card — whether that is on screen yet, a preview of it, and clearing it.
const props = defineProps<{ display: CardDisplay }>()

// The times tick on their own: a sleeping display's polls answer the same data, which vue-query
// hands back as the same object, so nothing else would re-render them. Read through computeds,
// so a tick that changes no wording renders nothing.
const now = useNow()
const seenLine = computed(() => displaySeenLine(props.display, now.value))
const sentAgo = computed(() => timeAgo(current.value?.sent_at ?? null, now.value) ?? 'just now')
const drawnAgo = computed(() => timeAgo(props.display.shown?.at ?? null, now.value) ?? 'just now')

const status = computed(() => cardDisplayStatus(props.display))
const current = computed(() => props.display.current)
const previewTarget = computed(
  () =>
    current.value && {
      display: props.display,
      game: current.value.game,
      cardId: current.value.card_id,
      face: current.value.face,
    },
)
const printing = computed(() =>
  current.value?.set_code
    ? `${current.value.set_code.toUpperCase()} #${current.value.collector_number}`
    : null,
)
const panel = computed(() => panelLine(props.display.panel))

const rename = useRenameCardDisplayMutation()
const unpair = useUnpairCardDisplayMutation()
const clear = useClearDisplayCardMutation()
const resend = useSendDisplayCardMutation()
const busy = computed(() => clear.isPending.value || resend.isPending.value)
const actionError = computed(() => clear.error.value ?? resend.error.value)

function onClear() {
  resend.reset()
  clear.mutate(props.display.id)
}

function onResend() {
  if (!current.value) return
  clear.reset()
  const { game, card_id: cardId, face } = current.value
  resend.mutate({ displayId: props.display.id, game, cardId, face })
}
</script>

<template>
  <DeviceCard
    :device="display"
    noun="card display"
    :chip="CARD_DISPLAY_CHIPS[status]"
    :detail="seenLine"
    :rename="rename"
    rename-note="The name shows when you send a card and on this page."
    :unpair="unpair"
    unpair-note="It stops receiving cards immediately. A card already on its screen may stay there until it next wakes."
  >
    <div v-if="current && previewTarget" class="flex flex-col gap-4 sm:flex-row">
      <DisplayPreview
        :target="previewTarget"
        :label="`${current.name} as ${display.name} shows it`"
        class="w-40 shrink-0 self-start"
      />
      <div class="min-w-0 space-y-3 text-sm">
        <div>
          <RouterLink
            :to="{ name: 'card', params: { game: current.game, id: current.card_id } }"
            class="font-medium underline-offset-2 hover:underline"
          >
            {{ current.name }}
          </RouterLink>
          <p class="text-muted-foreground text-xs">
            <template v-if="printing">{{ printing }} · </template>sent
            {{ sentAgo }}
          </p>
        </div>

        <p v-if="status === 'shown'">On its screen now, drawn {{ drawnAgo }}.</p>
        <p v-else-if="status === 'waiting'">
          It appears when the display next wakes. To see it sooner, press the display's button.
        </p>
        <div v-else class="flex items-start gap-1.5">
          <TriangleAlert class="text-destructive mt-0.5 size-4 shrink-0" />
          <p>
            The display woke but couldn't show this card<template v-if="display.shown?.detail"
              >: {{ display.shown.detail }}</template
            >. Send it again to retry.
          </p>
        </div>

        <div class="flex flex-wrap gap-2">
          <Button
            v-if="status === 'failed'"
            variant="outline"
            size="sm"
            type="button"
            :disabled="busy"
            @click="onResend"
          >
            <LoaderCircle v-if="resend.isPending.value" class="size-4 animate-spin" />
            Send again
          </Button>
          <Button variant="outline" size="sm" type="button" :disabled="busy" @click="onClear">
            <LoaderCircle v-if="clear.isPending.value" class="size-4 animate-spin" />
            Clear display
          </Button>
        </div>
      </div>
    </div>
    <p v-else class="text-muted-foreground text-sm">
      Nothing to show. Open a card and choose Send to display; a card still on the screen goes when
      the display next wakes.
    </p>

    <p v-if="actionError" class="text-destructive text-sm" role="alert">
      {{ displaySendErrorMessage(actionError) }}
    </p>
    <p v-if="panel" class="text-muted-foreground text-xs">Screen: {{ panel }}</p>
  </DeviceCard>
</template>
