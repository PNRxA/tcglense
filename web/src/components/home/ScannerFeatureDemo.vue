<script setup lang="ts">
import { Check, Plus, ScanLine } from '@lucide/vue'

// Mock of the scanner matching a card, for the signed-out Home. Decorative: it never opens a
// camera.
</script>

<template>
  <div class="grid flex-1 grid-cols-[minmax(0,1.1fr)_minmax(0,1fr)] items-stretch gap-3 sm:gap-4">
    <div
      class="from-foreground/15 to-foreground/5 relative flex min-h-52 items-center justify-center overflow-hidden rounded-lg border bg-gradient-to-br"
    >
      <div
        class="border-primary bg-card flex aspect-[5/7] h-4/5 max-h-52 -rotate-2 flex-col gap-1.5 rounded-lg border-2 p-2 shadow-sm"
      >
        <div class="bg-foreground/20 h-1.5 w-4/5 rounded-full"></div>
        <div class="from-primary/45 to-primary/10 flex-1 rounded-sm bg-gradient-to-br"></div>
        <div class="bg-foreground/15 h-1 w-1/2 rounded-full"></div>
        <div class="bg-foreground/10 h-1 rounded-full"></div>
        <div class="bg-foreground/10 mb-2 h-1 w-5/6 rounded-full"></div>
      </div>
      <span
        class="bg-background/90 text-success absolute bottom-2 left-2 inline-flex items-center gap-1 rounded-md px-2 py-1 text-xs font-medium"
      >
        <ScanLine class="size-3.5" />
        Locked on
      </span>
    </div>

    <div class="bg-card flex flex-col rounded-lg border p-3">
      <p class="flex items-center gap-1.5 text-xs font-semibold">
        <Check class="text-success size-3.5 shrink-0" />
        Artwork matched
      </p>
      <ul class="mt-3 flex-1 space-y-2 text-xs">
        <li class="border-primary/40 bg-primary/10 rounded-md border px-2 py-1.5">
          <span class="block truncate font-medium">Sol Ring</span>
          <span class="text-muted-foreground tabular-nums">C21 · #263</span>
        </li>
        <li class="rounded-md border px-2 py-1.5">
          <span class="block truncate font-medium">Sol Ring</span>
          <span class="text-muted-foreground tabular-nums">CMR · #472</span>
        </li>
      </ul>
      <p
        class="bg-primary/15 text-primary mt-3 flex items-center justify-center gap-1 rounded-md py-1.5 text-xs font-medium"
      >
        <Plus class="size-3.5" />
        Add 1 copy
      </p>
    </div>
  </div>
</template>
