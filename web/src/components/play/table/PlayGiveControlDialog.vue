<script setup lang="ts">
import { computed, watchEffect } from 'vue'
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '@/components/ui/dialog'
import { Button } from '@/components/ui/button'
import { usePlayTableContext } from '@/composables/usePlayTable'
import { cardName, controlReceivers, seatColor } from '@/lib/playTable'
import type { PlayCardView } from '@/lib/api/play'

// "Give control to…" — the receiver picker, for a table with more than one other seat still
// in the game (with exactly one, the menu names them and sends straight away). A dialog like
// "Attach to…", because the context menu has no submenus and a seat is a choice, not a place.
// The list is `controlReceivers`, the same rule the menu offered the entry by.
const table = usePlayTableContext()

// Only while the card is still the viewer's to give: one that left the battlefield or
// changed controller while the picker was open closes it, rather than leaving a dialog that
// claims nobody is left in the game.
const card = computed<PlayCardView | null>(() => {
  const id = table.giveControlFor.value
  const found = id === null ? null : (table.store.card(id) ?? null)
  if (!found || found.zone !== 'battlefield') return null
  return found.controller === table.store.mySeat?.id ? found : null
})

// …and forgets it: a picker closed that way never runs `close()`, and a remembered card would
// pop the picker open uninvited the moment it came back under my control.
watchEffect(() => {
  if (table.giveControlFor.value !== null && card.value === null) close()
})

const receivers = computed(() =>
  card.value ? controlReceivers(card.value, table.store.mySeat, table.store.seats) : [],
)

function close() {
  table.giveControlFor.value = null
}

function give(to: number) {
  const subject = card.value
  if (subject && table.canAct.value) {
    table.send({ type: 'give_control', card: subject.id, to })
  }
  close()
}
</script>

<template>
  <Dialog :open="card !== null" @update:open="(value: boolean) => !value && close()">
    <DialogContent
      anchor="top"
      class="bg-background flex w-[min(94vw,24rem)] flex-col rounded-xl border p-5 shadow-xl"
    >
      <DialogTitle>Give control of {{ card ? cardName(card) : '' }}</DialogTitle>
      <DialogDescription>It moves to their battlefield. You still own it.</DialogDescription>

      <p v-if="receivers.length === 0" class="text-muted-foreground mt-4 text-sm">
        There is nobody left in the game to give it to.
      </p>
      <ul v-else class="mt-4 flex flex-col gap-1.5">
        <li v-for="seat in receivers" :key="seat.id">
          <Button
            variant="outline"
            class="w-full justify-start gap-2"
            :data-play-give-to="seat.id"
            @click="give(seat.id)"
          >
            <span
              class="size-2 shrink-0 rounded-full"
              :style="{ backgroundColor: seatColor(seat.seat_index) }"
              aria-hidden="true"
            />
            <span class="truncate">{{ seat.name }}</span>
          </Button>
        </li>
      </ul>

      <div class="mt-4 flex justify-end gap-2">
        <Button variant="outline" @click="close">Cancel</Button>
      </div>
    </DialogContent>
  </Dialog>
</template>
