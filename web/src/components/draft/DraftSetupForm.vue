<script setup lang="ts">
import { computed, ref } from 'vue'
import { Loader2, PackageOpen } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import {
  DRAFT_DEFAULT_PACKS,
  DRAFT_DEFAULT_PLAYERS,
  DRAFT_MAX_PACKS,
  DRAFT_MAX_PLAYERS,
  DRAFT_MIN_PACKS,
  DRAFT_MIN_PLAYERS,
  type Product,
} from '@/lib/api'
import { draftTableProblem } from '@/lib/draft'

// The table: how many seats (you and the bots) and how many packs each opens. Every
// combination is offered — the guard below names the one rule a choice can break (the pack
// opener's ceiling, over the whole copies of the product it opens) rather than silently
// greying options out, and the server checks it again.
const props = defineProps<{
  product: Product | null
  /** Packs one copy of the product opens, once its booster data is in (the whole-copies rule). */
  packsPerCopy?: number | null
  busy?: boolean
  error?: string | null
}>()
const emit = defineEmits<{ start: [players: number, packs: number] }>()

const players = ref(DRAFT_DEFAULT_PLAYERS)
const packs = ref(DRAFT_DEFAULT_PACKS)

const range = (min: number, max: number) => Array.from({ length: max - min + 1 }, (_, i) => min + i)
const playerOptions = range(DRAFT_MIN_PLAYERS, DRAFT_MAX_PLAYERS)
const packOptions = range(DRAFT_MIN_PACKS, DRAFT_MAX_PACKS)

const problem = computed(() =>
  draftTableProblem(players.value, packs.value, props.packsPerCopy ?? null),
)
const canStart = computed(() => props.product !== null && problem.value === null && !props.busy)

function submit() {
  if (canStart.value) emit('start', players.value, packs.value)
}
</script>

<template>
  <form class="bg-card space-y-4 rounded-xl border p-4" @submit.prevent="submit">
    <h2 class="text-sm font-medium">2. Set the table</h2>
    <div class="grid grid-cols-2 gap-3">
      <label class="space-y-1 text-sm">
        <span class="text-muted-foreground block text-xs">Players (you + bots)</span>
        <select
          v-model.number="players"
          class="bg-background focus-visible:ring-ring/50 w-full rounded-md border px-2 py-1.5 outline-none focus-visible:ring-2"
          data-testid="draft-players"
        >
          <option v-for="n in playerOptions" :key="n" :value="n">{{ n }}</option>
        </select>
      </label>
      <label class="space-y-1 text-sm">
        <span class="text-muted-foreground block text-xs">Packs each</span>
        <select
          v-model.number="packs"
          class="bg-background focus-visible:ring-ring/50 w-full rounded-md border px-2 py-1.5 outline-none focus-visible:ring-2"
          data-testid="draft-packs"
        >
          <option v-for="n in packOptions" :key="n" :value="n">{{ n }}</option>
        </select>
      </label>
    </div>

    <p class="text-muted-foreground text-xs">
      You sit with {{ players - 1 }} {{ players - 1 === 1 ? 'bot' : 'bots' }}:
      {{ players * packs }} packs in all, {{ packs }} {{ packs === 1 ? 'round' : 'rounds' }} of
      picking.
    </p>
    <p v-if="problem" class="text-warning text-xs" role="status">{{ problem }}</p>

    <Button type="submit" class="w-full" :disabled="!canStart">
      <Loader2 v-if="busy" class="size-4 animate-spin" aria-hidden="true" />
      <PackageOpen v-else class="size-4" aria-hidden="true" />
      {{ busy ? 'Dealing…' : 'Start the draft' }}
    </Button>
    <p v-if="!product" class="text-muted-foreground text-xs">Choose a product to draft first.</p>
    <p v-else class="text-muted-foreground text-xs" data-testid="draft-setup-product">
      Drafting <span class="text-foreground font-medium">{{ product.name }}</span>
    </p>
    <p v-if="error" class="text-destructive text-sm" role="alert">{{ error }}</p>
  </form>
</template>
