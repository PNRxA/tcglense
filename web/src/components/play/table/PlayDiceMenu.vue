<script setup lang="ts">
import { Dices } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { usePlayTableContext } from '@/composables/usePlayTable'
import { PLAY_DICE } from '@/lib/playTable'

// Dice, the coin, and picking a player at random. The *result* never appears here: the server
// draws it and writes one public `random` line to the log, and the table's announcement banner
// (`PlayAnnouncements`) shows that line to everyone — players and spectators, the roller too.
// A roll only one player can read isn't a roll, it's a claim.
//
// The common dice stay one click each; anything odder (3d6, a d100) is "Custom roll…".
const table = usePlayTableContext()
</script>

<template>
  <DropdownMenu>
    <DropdownMenuTrigger as-child>
      <Button
        variant="outline"
        size="sm"
        :disabled="!table.canAct.value"
        aria-label="Roll or pick at random"
      >
        <Dices class="size-4" />
        <span class="hidden sm:inline">Roll</span>
      </Button>
    </DropdownMenuTrigger>
    <DropdownMenuContent align="end">
      <DropdownMenuItem v-for="sides in PLAY_DICE" :key="sides" @select="table.roll(sides)">
        d{{ sides }}
      </DropdownMenuItem>
      <DropdownMenuItem @select="table.rollOpen.value = true">Custom roll…</DropdownMenuItem>
      <DropdownMenuSeparator />
      <DropdownMenuItem @select="table.flipCoin()">Flip a coin</DropdownMenuItem>
      <template v-if="table.store.mySeatId !== null">
        <DropdownMenuSeparator />
        <DropdownMenuItem @select="table.randomPlayer(false)">Random player</DropdownMenuItem>
        <DropdownMenuItem
          :disabled="!table.canPickOpponent.value"
          @select="table.randomPlayer(true)"
        >
          Random opponent
        </DropdownMenuItem>
      </template>
    </DropdownMenuContent>
  </DropdownMenu>
</template>
