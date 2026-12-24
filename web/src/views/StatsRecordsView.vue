<script setup lang="ts">
import { computed, toRef } from 'vue'
import { CircleSlash } from '@lucide/vue'
import RecordCard from '@/components/stats/RecordCard.vue'
import StatsEmptyState from '@/components/stats/StatsEmptyState.vue'
import StatsMethodNote from '@/components/stats/StatsMethodNote.vue'
import StatsSkeleton from '@/components/stats/StatsSkeleton.vue'
import StatsSubpageHeader from '@/components/stats/StatsSubpageHeader.vue'
import StatsUnknownGame from '@/components/stats/StatsUnknownGame.vue'
import { useAlmanacRecords } from '@/composables/useAlmanac'
import { useStatsSubpage } from '@/composables/useStatsSubpage'
import { recordCopy, unavailableRecordNote } from '@/lib/almanacRecords'
import { isNotFound } from '@/lib/pageMeta'

// A game's catalog records: the longest, biggest, most-printed … cards, each linking to its
// card page. A record the catalog has nothing to rank for (no rulings imported) is named as
// unavailable — never shown as a row of zeros. Public catalog data, the same for every visitor.
const props = defineProps<{ game: string }>()
const game = toRef(props, 'game')
const query = useAlmanacRecords(game)
const notFound = computed(() => isNotFound(query.error.value))
const { page, gameName, unknownGame } = useStatsSubpage(game, 'records', notFound)

const records = computed(() => query.data.value)
const unavailable = computed(() =>
  (records.value?.unavailable ?? []).map((key) => ({
    key,
    title: recordCopy(key).title,
    note: unavailableRecordNote(key),
  })),
)
</script>

<template>
  <div class="mx-auto max-w-page px-4 pt-6 pb-10">
    <StatsSubpageHeader :game="game" :game-name="gameName" :page="page" />

    <StatsUnknownGame v-if="unknownGame" :game="game" />
    <StatsSkeleton v-else-if="query.isPending.value" :cards="6" />
    <p v-else-if="query.isError.value || !records" class="text-destructive py-12">
      Couldn't load the records. Please retry.
    </p>
    <div v-else class="space-y-6">
      <StatsEmptyState
        v-if="!records.records.length"
        :icon="page.icon"
        title="No records yet."
        data-test="records-empty"
      >
        The catalog has no cards to rank yet; the records fill in once it does.
      </StatsEmptyState>
      <div v-else class="grid gap-4 md:grid-cols-2 xl:grid-cols-3 2xl:grid-cols-4">
        <RecordCard
          v-for="record in records.records"
          :key="record.key"
          :data-record="record.key"
          :game="game"
          :record="record"
        />
      </div>
      <ul v-if="unavailable.length" class="space-y-1" data-test="unavailable-records">
        <li
          v-for="item in unavailable"
          :key="item.key"
          class="text-muted-foreground flex items-start gap-2 text-sm"
        >
          <CircleSlash class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
          <span
            ><span class="text-foreground font-medium">{{ item.title }}</span
            >: {{ item.note }}</span
          >
        </li>
      </ul>
      <StatsMethodNote :method="records.method" />
    </div>
  </div>
</template>
