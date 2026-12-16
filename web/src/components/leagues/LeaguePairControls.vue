<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { Shuffle } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group'
import type { LeagueDetail } from '@/lib/api'
import type { LeaguePairingMethod, PairRoundBody } from '@/lib/api/leagues'
import {
  LEAGUE_POD_SIZE_MAX,
  LEAGUE_POD_SIZE_MIN,
  nextRoundNumber,
  pairBlockedReason,
} from '@/lib/leagues'

// Draw the next round. The server does the drawing (a fair shuffle — the client never supplies
// an order); this only picks the method and, for one round, a different pod size. While the
// round can't be drawn the button is disabled and the reason is shown, mirroring the server's
// own refusals (`pairBlockedReason`).
const props = defineProps<{ detail: LeagueDetail; busy?: boolean }>()
const emit = defineEmits<{ pair: [body: PairRoundBody] }>()

const method = ref<LeaguePairingMethod>('swiss')
/** Blank = the league's own pod size. */
const podSize = ref<number | ''>('')

const blocked = computed(() => pairBlockedReason(props.detail))
const next = computed(() => nextRoundNumber(props.detail))

// A new round is a fresh choice: don't carry one round's override into the next.
watch(next, () => (podSize.value = ''))

const methodModel = computed({
  get: () => method.value,
  set: (value: string) => {
    if (value === 'swiss' || value === 'random') method.value = value
  },
})

function pair() {
  const size = podSize.value === '' ? undefined : Number(podSize.value)
  emit('pair', { method: method.value, pod_size: size })
}
</script>

<template>
  <form class="bg-muted/40 space-y-3 rounded-xl border p-3" @submit.prevent="pair">
    <div class="flex flex-wrap items-end gap-3">
      <div class="space-y-1">
        <span id="league-pair-method" class="text-muted-foreground block text-xs">Pairing</span>
        <ToggleGroup
          v-model="methodModel"
          type="single"
          variant="outline"
          size="sm"
          aria-labelledby="league-pair-method"
        >
          <ToggleGroupItem value="swiss" title="Like scores meet; ties drawn at random">
            Swiss
          </ToggleGroupItem>
          <ToggleGroupItem value="random" title="A fresh random draw">Random</ToggleGroupItem>
        </ToggleGroup>
      </div>
      <div class="w-24 space-y-1">
        <Label for="league-pair-pod" class="text-muted-foreground text-xs">Pod size</Label>
        <Input
          id="league-pair-pod"
          v-model.number="podSize"
          type="number"
          inputmode="numeric"
          :min="LEAGUE_POD_SIZE_MIN"
          :max="LEAGUE_POD_SIZE_MAX"
          :placeholder="String(detail.league.pod_size)"
          class="h-8"
        />
      </div>
      <Button
        type="submit"
        size="sm"
        class="ml-auto"
        :disabled="busy || blocked !== null"
        :aria-describedby="blocked ? 'league-pair-blocked' : undefined"
      >
        <Shuffle class="size-4" /> Pair round {{ next }}
      </Button>
    </div>
    <p v-if="blocked" id="league-pair-blocked" class="text-muted-foreground text-xs">
      {{ blocked }}
    </p>
  </form>
</template>
