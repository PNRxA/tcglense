<script setup lang="ts">
import { computed } from 'vue'
import { Button } from '@/components/ui/button'
import ArtistLeaderboardRow from '@/components/stats/ArtistLeaderboardRow.vue'
import type { ArtistRow, ArtistSort } from '@/lib/api'
import { ARTIST_SORT_OPTIONS, leaderboardSummary } from '@/lib/artistStats'

// The artist leaderboard card: the ordering toggle (printings or distinct artworks — a URL
// parameter, owned by the page), the rows, and a "Show all" for the rest of the API's cut.
const sort = defineModel<ArtistSort>('sort', { required: true })
const expanded = defineModel<boolean>('expanded', { required: true })
const props = defineProps<{
  game: string
  rows: readonly ArtistRow[]
  hiddenRows: number
  totalArtists: number
  minArtworks: number
  tagsLoaded: boolean
}>()

const summary = computed(() =>
  leaderboardSummary(props.rows.length, props.rows.length + props.hiddenRows, props.totalArtists),
)
</script>

<template>
  <section class="bg-card rounded-xl border p-4 shadow-sm">
    <div class="flex flex-wrap items-start justify-between gap-3">
      <div class="min-w-0">
        <h2 class="text-base font-semibold">Most prolific artists</h2>
        <p class="text-muted-foreground mt-0.5 text-xs">
          {{ summary }}
          <template v-if="tagsLoaded">
            Signature tags are the art tags an artist paints more often than the catalog does.
          </template>
        </p>
      </div>
      <div
        class="bg-muted/50 flex items-center gap-1 rounded-lg p-0.5"
        role="group"
        aria-label="Rank artists by"
      >
        <Button
          v-for="opt in ARTIST_SORT_OPTIONS"
          :key="opt.value"
          type="button"
          :variant="sort === opt.value ? 'secondary' : 'ghost'"
          size="sm"
          class="h-8 px-2.5 text-xs font-medium"
          :aria-pressed="sort === opt.value"
          @click="sort = opt.value"
        >
          {{ opt.label }}
        </Button>
      </div>
    </div>
    <!-- Two columns once each fits a row's name and figures; ranks read down them. -->
    <div v-if="rows.length" class="@container mt-2">
      <ol class="gap-x-10 *:break-inside-avoid *:border-b @5xl:columns-2">
        <ArtistLeaderboardRow
          v-for="(artist, index) in rows"
          :key="artist.name"
          :game="game"
          :rank="index + 1"
          :artist="artist"
          :min-artworks="minArtworks"
          :tags-loaded="tagsLoaded"
        />
      </ol>
    </div>
    <p v-else class="text-muted-foreground py-8 text-center text-sm">
      No printing in the catalog credits an artist yet.
    </p>
    <Button
      v-if="hiddenRows > 0 || expanded"
      variant="ghost"
      size="sm"
      class="mt-2 w-full"
      @click="expanded = !expanded"
    >
      {{ expanded ? 'Show fewer' : `Show ${hiddenRows} more` }}
    </Button>
  </section>
</template>
