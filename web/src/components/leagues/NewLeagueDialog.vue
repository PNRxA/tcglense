<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { Plus } from '@lucide/vue'
import { Button, buttonVariants } from '@/components/ui/button'
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
  DialogTrigger,
} from '@/components/ui/dialog'
import { Label } from '@/components/ui/label'
import { Textarea } from '@/components/ui/textarea'
import LeagueSettingsFields from '@/components/leagues/LeagueSettingsFields.vue'
import type { NewLeagueBody } from '@/lib/api/leagues'
import { LEAGUE_MAX_PLAYERS, parseRosterNames, type LeagueSettingsForm } from '@/lib/leagues'

// Start a league: its shape (format, pod size, life, scoring) and, optionally, who's in it.
// The roster is a plain list of names — decks are set per player later, on the league page.
defineProps<{ game: string; busy?: boolean; error?: string | null }>()
const emit = defineEmits<{ create: [body: NewLeagueBody] }>()

const open = defineModel<boolean>('open', { default: false })

function blank(): LeagueSettingsForm {
  return {
    name: '',
    format: '',
    podSize: 4,
    startingLife: 40,
    winPoints: 3,
    drawPoints: 1,
    lossPoints: 0,
  }
}

const form = ref<LeagueSettingsForm>(blank())
const roster = ref('')
const names = computed(() => parseRosterNames(roster.value))

watch(open, (isOpen) => {
  if (!isOpen) return
  form.value = blank()
  roster.value = ''
})

function submit() {
  const value = form.value
  emit('create', {
    name: value.name.trim(),
    format: value.format.trim() || undefined,
    pod_size: value.podSize,
    starting_life: value.startingLife,
    win_points: value.winPoints,
    draw_points: value.drawPoints,
    loss_points: value.lossPoints,
    players: names.value,
  })
}
</script>

<template>
  <Dialog v-model:open="open">
    <DialogTrigger as-child>
      <Button :disabled="busy"><Plus class="size-4" /> New league</Button>
    </DialogTrigger>
    <DialogContent
      anchor="top"
      class="bg-background max-h-[85dvh] w-[min(92vw,32rem)] overflow-y-auto rounded-xl border p-6 shadow-xl"
    >
      <DialogTitle>New league</DialogTitle>
      <DialogDescription>
        Pair rounds, play each table on the life counter, and the standings keep themselves.
      </DialogDescription>

      <form class="mt-4 space-y-5" @submit.prevent="submit">
        <LeagueSettingsFields v-model="form" :game="game" id-prefix="new-league" />

        <div class="space-y-2">
          <Label for="new-league-players">
            Players <span class="text-muted-foreground">(optional)</span>
          </Label>
          <Textarea
            id="new-league-players"
            v-model="roster"
            rows="4"
            placeholder="One name per line"
            aria-describedby="new-league-players-hint"
          />
          <p id="new-league-players-hint" class="text-muted-foreground text-xs">
            {{ names.length }} {{ names.length === 1 ? 'player' : 'players' }} (up to
            {{ LEAGUE_MAX_PLAYERS }}). You can add more, and set their decks, later.
          </p>
        </div>

        <p v-if="error" class="text-destructive text-sm" role="alert">{{ error }}</p>

        <div class="flex justify-end gap-2">
          <DialogClose :class="buttonVariants({ variant: 'ghost' })">Cancel</DialogClose>
          <Button
            type="submit"
            :disabled="busy || !form.name.trim() || names.length > LEAGUE_MAX_PLAYERS"
          >
            Create league
          </Button>
        </div>
      </form>
    </DialogContent>
  </Dialog>
</template>
