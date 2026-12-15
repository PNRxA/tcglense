<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { Button, buttonVariants } from '@/components/ui/button'
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from '@/components/ui/dialog'
import { Label } from '@/components/ui/label'
import LeagueRoundSelect from '@/components/leagues/LeagueRoundSelect.vue'
import type { LeagueDetail } from '@/lib/api'
import type { NewLeagueMatchBody } from '@/lib/api/leagues'
import { defaultRound, LEAGUE_POD_SIZE_MAX } from '@/lib/leagues'

// Pair a table by hand — for when the pod sat down without asking the app. Pick who's playing
// (they sit in roster order); one player alone is a bye. Dropped members aren't offered.
const props = defineProps<{ detail: LeagueDetail; busy?: boolean; error?: string | null }>()
const emit = defineEmits<{ create: [body: NewLeagueMatchBody] }>()

const open = defineModel<boolean>('open', { required: true })

const selected = ref<number[]>([])
const round = ref(1)
const candidates = computed(() => props.detail.players.filter((player) => !player.dropped))

watch(open, (isOpen) => {
  if (!isOpen) return
  selected.value = []
  round.value = defaultRound(props.detail)
})

const ordered = computed(() =>
  candidates.value.filter((player) => selected.value.includes(player.id)).map((p) => p.id),
)

function submit() {
  emit('create', { player_ids: ordered.value, round: round.value })
}
</script>

<template>
  <Dialog v-model:open="open">
    <DialogContent
      anchor="top"
      class="bg-background max-h-[85dvh] w-[min(92vw,28rem)] overflow-y-auto rounded-xl border p-6 shadow-xl"
    >
      <DialogTitle>Add a table</DialogTitle>
      <DialogDescription>
        Choose who sits at it — they take their seats in roster order. Pick one player for a bye.
      </DialogDescription>
      <form class="mt-4 space-y-4" @submit.prevent="submit">
        <fieldset>
          <legend class="mb-2 text-sm font-medium">Players</legend>
          <div class="grid gap-1 sm:grid-cols-2">
            <label
              v-for="player in candidates"
              :key="player.id"
              class="hover:bg-accent/40 flex min-h-10 items-center gap-2 rounded-md px-2 text-sm"
            >
              <input v-model="selected" type="checkbox" :value="player.id" class="rounded border" />
              <span class="truncate">{{ player.name }}</span>
            </label>
          </div>
          <p v-if="!candidates.length" class="text-muted-foreground text-sm">
            No active players to seat.
          </p>
        </fieldset>

        <div class="space-y-2">
          <Label for="league-table-round">Round</Label>
          <LeagueRoundSelect id="league-table-round" v-model="round" :detail="detail" />
        </div>

        <p class="text-muted-foreground text-xs" aria-live="polite">
          <template v-if="ordered.length === 1"
            >A bye — scored as a win, not a game played.</template
          >
          <template v-else-if="ordered.length > LEAGUE_POD_SIZE_MAX">
            A table seats at most {{ LEAGUE_POD_SIZE_MAX }}.
          </template>
          <template v-else-if="ordered.length">A table of {{ ordered.length }}.</template>
        </p>

        <p v-if="error" class="text-destructive text-sm" role="alert">{{ error }}</p>

        <div class="flex justify-end gap-2">
          <DialogClose :class="buttonVariants({ variant: 'ghost' })">Cancel</DialogClose>
          <Button
            type="submit"
            :disabled="busy || !ordered.length || ordered.length > LEAGUE_POD_SIZE_MAX"
          >
            {{ ordered.length === 1 ? 'Add bye' : 'Add table' }}
          </Button>
        </div>
      </form>
    </DialogContent>
  </Dialog>
</template>
