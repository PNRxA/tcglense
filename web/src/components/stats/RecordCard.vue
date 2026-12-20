<script setup lang="ts">
import { computed } from 'vue'
import CardImage from '@/components/cards/CardImage.vue'
import CardModalLink from '@/components/cards/CardModalLink.vue'
import type { AlmanacRecord } from '@/lib/api'
import { formatRecordValue, recordCopy, recordValueParts } from '@/lib/almanacRecords'

// One of the catalog's records: its title and what it measures, then its holders (at most
// five, best first — ties already broken by name on the server), each opening its card in the
// shared card modal (`CardModalLink`).
const props = defineProps<{ game: string; record: AlmanacRecord }>()
const copy = computed(() => recordCopy(props.record.key))
</script>

<template>
  <section class="bg-card min-w-0 rounded-xl border p-4 shadow-sm">
    <h2 class="text-base font-semibold">{{ copy.title }}</h2>
    <p v-if="copy.blurb" class="text-muted-foreground mt-0.5 text-xs">{{ copy.blurb }}</p>
    <ol class="mt-3 space-y-1">
      <li v-for="(entry, i) in record.entries" :key="`${entry.card.id}-${i}`">
        <CardModalLink
          :game="game"
          :id="entry.card.id"
          class="group hover:bg-muted/50 relative -mx-2 flex items-center gap-3 rounded-md px-2 py-1.5"
        >
          <span class="text-muted-foreground w-4 shrink-0 text-right text-xs tabular-nums">
            {{ i + 1 }}
          </span>
          <CardImage
            :game="game"
            :id="entry.card.id"
            :name="entry.card.name"
            :has-image="entry.card.has_image"
            size="small"
            class="w-10 shrink-0"
          />
          <span class="min-w-0 flex-1">
            <span class="block truncate text-sm font-medium group-hover:underline">
              {{ entry.card.name }}
            </span>
            <span class="text-muted-foreground block truncate text-xs">
              {{ entry.card.set_name }}
            </span>
          </span>
          <span class="shrink-0 text-right">
            <span class="sr-only">
              {{ formatRecordValue(record.unit, entry.value, entry.detail) }}
            </span>
            <span class="block text-sm font-semibold tabular-nums" aria-hidden="true">
              {{ recordValueParts(record.unit, entry.value, entry.detail).figure }}
            </span>
            <span class="text-muted-foreground block text-xs" aria-hidden="true">
              {{ recordValueParts(record.unit, entry.value, entry.detail).unit }}
            </span>
          </span>
        </CardModalLink>
      </li>
    </ol>
  </section>
</template>
