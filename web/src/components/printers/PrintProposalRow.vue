<script setup lang="ts">
import { computed } from 'vue'
import { Check, LoaderCircle, Ticket, TriangleAlert, X } from '@lucide/vue'
import CardImage from '@/components/cards/CardImage.vue'
import { Button } from '@/components/ui/button'
import {
  NumberField,
  NumberFieldContent,
  NumberFieldDecrement,
  NumberFieldIncrement,
  NumberFieldInput,
} from '@/components/ui/number-field'
import { MAX_PRINT_COPIES } from '@/lib/api'
import type { ProposalItem } from '@/composables/usePrintProposals'

// One print the assistant proposes: the card, or the slip in words, how many copies, and what
// became of it once Print was pressed.
const props = defineProps<{ item: ProposalItem; game: string }>()
const copies = defineModel<number>('copies', { required: true })
const emit = defineEmits<{ remove: [] }>()

const view = computed(() => {
  const { proposal } = props.item
  if (proposal.kind === 'card') {
    const { card } = proposal
    const printing = `${card.set_name} #${card.collector_number}`
    return { title: card.name, line: stats(card), text: printing }
  }
  const { custom } = proposal.slip
  return {
    title: proposal.title,
    line: custom ? stats(custom) : 'Tabletop slip',
    text: custom?.text ?? '',
  }
})

function stats(of: {
  type_line?: string | null
  power?: string | null
  toughness?: string | null
}) {
  const size = of.power && of.toughness ? `${of.power}/${of.toughness}` : ''
  return [size, of.type_line].filter(Boolean).join(' ')
}

/** Editable, and removable, until it is on its way. */
const editable = computed(() => props.item.status === 'ready' || props.item.status === 'failed')
</script>

<template>
  <li class="flex gap-3 py-3">
    <CardImage
      v-if="item.proposal.kind === 'card'"
      :id="item.proposal.card.id"
      :game="game"
      :name="item.proposal.card.name"
      size="small"
      class="w-16 shrink-0 self-start"
    />
    <div
      v-else
      class="bg-muted text-muted-foreground flex aspect-[61/85] w-16 shrink-0 items-center justify-center self-start rounded"
      aria-hidden="true"
    >
      <Ticket class="size-6" />
    </div>

    <div class="min-w-0 flex-1 space-y-2">
      <div class="flex items-start gap-2">
        <div class="min-w-0 flex-1">
          <p class="text-sm font-medium break-words">{{ view.title }}</p>
          <p v-if="view.line" class="text-muted-foreground text-xs">{{ view.line }}</p>
          <p v-if="view.text" class="text-muted-foreground text-xs whitespace-pre-line">
            {{ view.text }}
          </p>
        </div>
        <!-- Gone once it is sent: removing it here would not cancel the print. -->
        <Button
          v-if="editable"
          type="button"
          variant="ghost"
          size="icon-sm"
          class="max-md:size-11 max-md:-mt-2 max-md:-mr-2"
          :aria-label="`Remove ${view.title}`"
          @click="emit('remove')"
        >
          <X class="size-4" />
        </Button>
      </div>

      <NumberField
        v-if="editable"
        v-model="copies"
        :min="1"
        :max="MAX_PRINT_COPIES"
        :step="1"
        class="w-32"
      >
        <NumberFieldContent>
          <NumberFieldDecrement />
          <NumberFieldInput :aria-label="`Copies of ${view.title}`" />
          <NumberFieldIncrement />
        </NumberFieldContent>
      </NumberField>
      <p v-else class="text-muted-foreground text-xs">
        {{ copies }} {{ copies === 1 ? 'copy' : 'copies' }}
      </p>

      <div role="status" class="text-sm">
        <span v-if="item.status === 'sending'" class="text-muted-foreground flex gap-1.5">
          <LoaderCircle class="mt-0.5 size-4 shrink-0 animate-spin" /> Sending…
        </span>
        <span v-else-if="item.status === 'sent'" class="text-success flex gap-1.5">
          <Check class="mt-0.5 size-4 shrink-0" /> Sent
        </span>
        <span
          v-else-if="item.error"
          class="flex gap-1.5"
          :class="item.status === 'unsure' ? 'text-warning' : 'text-destructive'"
        >
          <TriangleAlert class="mt-0.5 size-4 shrink-0" /> {{ item.error }}
        </span>
      </div>
    </div>
  </li>
</template>
