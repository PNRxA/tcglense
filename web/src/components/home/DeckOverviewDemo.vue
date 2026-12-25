<script setup lang="ts">
// Mock of a deck page's overview (the glance chips and the card-role bars), for the signed-out
// Home. Decorative, with made-up values.

// Worded like `lib/deckOverview.ts`'s chips, but frozen as strings here.
const glances = [
  { label: 'Legal in Commander', class: 'bg-success/15 text-success' },
  { label: 'Bracket 3', class: 'bg-foreground/10' },
  { label: '2 combos', class: 'bg-foreground/10' },
  { label: 'Mana base short on U', class: 'bg-warning/15 text-warning' },
]

// Drawn as a share of the biggest count, so the bars read as a comparison.
const roles = [
  { label: 'Ramp', count: 11, colour: 'var(--chart-1)' },
  { label: 'Draw', count: 12, colour: 'var(--chart-2)' },
  { label: 'Removal', count: 9, colour: 'var(--chart-3)' },
  { label: 'Wipes', count: 4, colour: 'var(--chart-4)' },
]
const roleMax = Math.max(...roles.map((role) => role.count))
</script>

<template>
  <div>
    <div class="flex items-baseline justify-between gap-3">
      <span class="truncate text-sm font-semibold">Atraxa, Praetors' Voice</span>
      <span class="text-muted-foreground shrink-0 text-xs tabular-nums">100 cards</span>
    </div>
    <div class="mt-3 flex flex-wrap gap-1.5">
      <span
        v-for="glance in glances"
        :key="glance.label"
        class="rounded-md px-2 py-1 text-xs font-medium"
        :class="glance.class"
      >
        {{ glance.label }}
      </span>
    </div>
    <div class="mt-5 space-y-3">
      <div v-for="role in roles" :key="role.label" class="flex items-center gap-3 text-xs">
        <span class="text-muted-foreground w-14 shrink-0">{{ role.label }}</span>
        <span class="bg-foreground/10 h-2 min-w-0 flex-1 overflow-hidden rounded-full">
          <span
            class="block h-full rounded-full"
            :style="{ width: `${(role.count / roleMax) * 100}%`, background: role.colour }"
          ></span>
        </span>
        <span class="w-5 shrink-0 text-right font-medium tabular-nums">{{ role.count }}</span>
      </div>
    </div>
  </div>
</template>
