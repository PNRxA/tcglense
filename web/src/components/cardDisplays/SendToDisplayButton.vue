<script setup lang="ts">
import { defineAsyncComponent, ref } from 'vue'
import { Tablet } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import { useCardDisplays } from '@/composables/cardDisplayQueries'
import type { DisplayableCard } from '@/composables/useSendToDisplay'

// "Send to display" on a card — PrintCardButton's twin, and rendered on the same terms: ONLY
// for a signed-in user with at least one paired display (`hasDisplays` also stays false when
// the server runs without `card_displays_enabled`, so no request is ever made there). The
// dialog loads on first open.
defineProps<{ game: string; card: DisplayableCard }>()

const SendToDisplayDialog = defineAsyncComponent(
  () => import('@/components/cardDisplays/SendToDisplayDialog.vue'),
)

const { hasDisplays } = useCardDisplays()
const open = ref(false)
const opened = ref(false)

function show() {
  opened.value = true
  open.value = true
}
</script>

<template>
  <div v-if="hasDisplays">
    <Button variant="outline" size="sm" type="button" class="w-full" @click="show">
      <Tablet class="size-4" />
      Send to display
    </Button>
    <SendToDisplayDialog v-if="opened" v-model:open="open" :game="game" :card="card" />
  </div>
</template>
