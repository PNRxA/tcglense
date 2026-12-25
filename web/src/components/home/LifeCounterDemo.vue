<script setup lang="ts">
// Mock of the life counter's table, for the signed-out Home. Decorative, with made-up values.
const seats = [
  { name: 'Sam', life: 40, note: 'Atraxa' },
  { name: 'Priya', life: 33, note: 'Poison 3' },
  { name: 'Jo', life: 28, note: 'Energy 2', delta: '+4', deltaClass: 'bg-success/15 text-success' },
  {
    name: 'Alex',
    life: 4,
    // A low total reads warning, as the real mat's does.
    lifeClass: 'text-warning',
    note: 'Cmdr damage 15',
    delta: '−3',
    deltaClass: 'bg-destructive/15 text-destructive',
  },
]
</script>

<template>
  <div class="grid flex-1 grid-cols-2 gap-2">
    <div
      v-for="seat in seats"
      :key="seat.name"
      class="bg-card flex min-w-0 flex-col justify-center rounded-lg border px-3 py-2.5"
    >
      <div class="flex h-5 items-center justify-between gap-2 text-xs">
        <span class="truncate font-medium">{{ seat.name }}</span>
        <span
          v-if="seat.delta"
          class="shrink-0 rounded-md px-1.5 py-0.5 font-medium tabular-nums"
          :class="seat.deltaClass"
        >
          {{ seat.delta }}
        </span>
      </div>
      <div class="text-3xl font-semibold tabular-nums" :class="seat.lifeClass">
        {{ seat.life }}
      </div>
      <div class="text-muted-foreground mt-0.5 truncate text-xs">{{ seat.note }}</div>
    </div>
  </div>
</template>
