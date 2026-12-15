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
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import SeatLinkField from '@/components/life/SeatLinkField.vue'
import type { LeaguePlayer } from '@/lib/api'
import { LEAGUE_PLAYER_NAME_MAX, type LeaguePlayerForm } from '@/lib/leagues'

// Add a roster member or edit one: a name, and the deck (or commander) a started game seats them
// with. The link is the life counter's own seat control (`SeatLinkField`), so a league default
// and a seat are chosen the same way and can't disagree on the deck-xor-commander rule.
const props = defineProps<{
  /** The member to edit; `null` adds a new one. */
  player: LeaguePlayer | null
  game: string
  busy?: boolean
  error?: string | null
}>()
const emit = defineEmits<{ save: [value: LeaguePlayerForm] }>()

const open = defineModel<boolean>('open', { required: true })

const name = ref('')
const deckId = ref<number | null>(null)
const commanderCardId = ref<string | null>(null)

watch(open, (isOpen) => {
  if (!isOpen) return
  name.value = props.player?.name ?? ''
  deckId.value = props.player?.deck_id ?? null
  commanderCardId.value = props.player?.commander_card_id ?? null
})

function submit() {
  emit('save', {
    name: name.value.trim(),
    deck_id: deckId.value,
    commander_card_id: commanderCardId.value,
  })
}
</script>

<template>
  <Dialog v-model:open="open">
    <DialogContent
      anchor="top"
      class="bg-background max-h-[85dvh] w-[min(92vw,28rem)] overflow-y-auto rounded-xl border p-6 shadow-xl"
    >
      <DialogTitle>{{ player ? `Edit ${player.name}` : 'Add a player' }}</DialogTitle>
      <DialogDescription>
        Their deck (or commander) is what a started game seats them with. Renaming never changes
        games already played.
      </DialogDescription>
      <form class="mt-4 space-y-4" @submit.prevent="submit">
        <div class="space-y-2">
          <Label for="league-player-name">Name</Label>
          <Input
            id="league-player-name"
            v-model="name"
            required
            :maxlength="LEAGUE_PLAYER_NAME_MAX"
            autocomplete="off"
          />
        </div>
        <div class="space-y-2">
          <Label>Default deck</Label>
          <SeatLinkField
            :game="game"
            :deck-id="deckId"
            :commander-card-id="commanderCardId"
            :commander-name="player?.commander_name"
            :seat-label="name.trim() || 'this player'"
            @update:deck-id="(value) => (deckId = value)"
            @update:commander-card-id="(value) => (commanderCardId = value)"
          />
        </div>
        <p v-if="error" class="text-destructive text-sm" role="alert">{{ error }}</p>
        <div class="flex justify-end gap-2">
          <DialogClose :class="buttonVariants({ variant: 'ghost' })">Cancel</DialogClose>
          <Button type="submit" :disabled="busy || !name.trim()">
            {{ player ? 'Save' : 'Add player' }}
          </Button>
        </div>
      </form>
    </DialogContent>
  </Dialog>
</template>
