<script setup lang="ts">
import { ref, watch } from 'vue'
import { Button, buttonVariants } from '@/components/ui/button'
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from '@/components/ui/dialog'
import LeagueSettingsFields from '@/components/leagues/LeagueSettingsFields.vue'
import type { League } from '@/lib/api'
import type { LeaguePatchBody } from '@/lib/api/leagues'
import type { LeagueSettingsForm } from '@/lib/leagues'

// Edit a league's header. Allowed on a finished league too (the server only freezes the roster
// and matches); a scoring change re-scores every recorded result, which the copy says.
const props = defineProps<{ league: League; game: string; busy?: boolean; error?: string | null }>()
const emit = defineEmits<{ save: [body: LeaguePatchBody] }>()

const open = defineModel<boolean>('open', { required: true })

function fromLeague(league: League): LeagueSettingsForm {
  return {
    name: league.name,
    format: league.format ?? '',
    podSize: league.pod_size,
    startingLife: league.starting_life,
    winPoints: league.win_points,
    drawPoints: league.draw_points,
    lossPoints: league.loss_points,
  }
}

const form = ref<LeagueSettingsForm>(fromLeague(props.league))
watch(open, (isOpen) => {
  if (isOpen) form.value = fromLeague(props.league)
})

function submit() {
  const value = form.value
  emit('save', {
    name: value.name.trim(),
    // Blank clears the format server-side.
    format: value.format.trim(),
    pod_size: value.podSize,
    starting_life: value.startingLife,
    win_points: value.winPoints,
    draw_points: value.drawPoints,
    loss_points: value.lossPoints,
  })
}
</script>

<template>
  <Dialog v-model:open="open">
    <DialogContent
      anchor="top"
      class="bg-background max-h-[85dvh] w-[min(92vw,32rem)] overflow-y-auto rounded-xl border p-6 shadow-xl"
    >
      <DialogTitle>League settings</DialogTitle>
      <DialogDescription>
        Pod size and starting life apply to rounds and games from now on. Changing the points
        re-scores every result already recorded.
      </DialogDescription>
      <form class="mt-4 space-y-5" @submit.prevent="submit">
        <LeagueSettingsFields v-model="form" :game="game" id-prefix="league-settings" />
        <p v-if="error" class="text-destructive text-sm" role="alert">{{ error }}</p>
        <div class="flex justify-end gap-2">
          <DialogClose :class="buttonVariants({ variant: 'ghost' })">Cancel</DialogClose>
          <Button type="submit" :disabled="busy || !form.name.trim()">Save</Button>
        </div>
      </form>
    </DialogContent>
  </Dialog>
</template>
