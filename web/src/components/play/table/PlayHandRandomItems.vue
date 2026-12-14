<script setup lang="ts">
import { DropdownMenuItem, DropdownMenuSeparator } from '@/components/ui/dropdown-menu'
import { usePlayTableContext } from '@/composables/usePlayTable'
import { PLAY_HAND_RANDOM } from '@/lib/playTable'

// The hand-wide at-random verbs ("discard a card at random"), as a run of entries in the
// library menu beside Mulligan — the other thing you do to your whole hand. Each asks how many
// (`randomFromHand`), and the server picks which; with an empty hand there is nothing to pick.
const table = usePlayTableContext()
</script>

<template>
  <DropdownMenuSeparator />
  <DropdownMenuItem
    v-for="item in PLAY_HAND_RANDOM"
    :key="item.outcome"
    :disabled="!table.canAct.value || table.handRandomLimit.value === 0"
    @select="table.randomFromHand(item.outcome)"
  >
    {{ item.label }}
  </DropdownMenuItem>
</template>
