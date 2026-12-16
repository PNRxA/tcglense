<script setup lang="ts">
import { computed } from 'vue'
import { Info } from '@lucide/vue'
import type { AlmanacMethod } from '@/lib/api'
import { designNote, methodNotes } from '@/lib/almanac'

// "How this is counted" — the footnote every catalog-statistics page closes on, worded from the
// payload's own `method` (what one unit is, what each rule left out and how many), so the page
// never restates a counting rule the server might change.
const props = defineProps<{ method: AlmanacMethod }>()
const notes = computed(() => methodNotes(props.method))
const design = computed(() => designNote(props.method))
</script>

<template>
  <details class="bg-card rounded-xl border p-4 text-sm shadow-sm">
    <summary class="flex w-fit cursor-pointer items-center gap-1.5 font-medium">
      <Info class="text-muted-foreground size-4" aria-hidden="true" />
      How this is counted
    </summary>
    <div class="text-muted-foreground mt-3 space-y-3">
      <p v-if="method.as_of">Counted from the card data as of {{ method.as_of }}.</p>
      <ul class="list-disc space-y-1 pl-5">
        <li v-for="line in notes.units" :key="line">{{ line }}</li>
      </ul>
      <div>
        <p>Left out of every figure (printings in brackets):</p>
        <ul class="mt-1 list-disc space-y-1 pl-5">
          <li v-for="line in notes.excluded" :key="line">{{ line }}</li>
        </ul>
      </div>
      <p>{{ design }}</p>
    </div>
  </details>
</template>
