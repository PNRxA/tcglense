<script setup lang="ts">
import { computed } from 'vue'
import type { ArtistStats } from '@/lib/api'
import { formatShare } from '@/lib/artistStats'

// The page's headline tiles: how many artists, printings and distinct artworks the counts are
// over, and — when the art-tag data is loaded — how much of the art is tagged (every tag share
// on the page is over tagged artworks only). Each figure is the API's own.
const props = defineProps<{ stats: ArtistStats }>()

const artists = computed(() => props.stats.artists)
const tiles = computed(() => {
  const a = artists.value
  const tiles = [
    {
      label: 'Artists',
      value: a.total_artists.toLocaleString(),
      note: `${a.multi_artist_printings.toLocaleString()} co-credited printings count for each artist`,
    },
    {
      label: 'Printings',
      value: a.printings.toLocaleString(),
      note: `${a.credited_printings.toLocaleString()} with an artist credit`,
    },
    {
      label: 'Artworks',
      value: a.illustrations.toLocaleString(),
      note: 'Distinct illustrations — a reprint of the same art counts once',
    },
  ]
  const tags = props.stats.art_tags
  if (tags) {
    tiles.push({
      label: 'Tagged artworks',
      value: tags.tagged_artworks.toLocaleString(),
      note: `${formatShare(tags.artworks ? tags.tagged_artworks / tags.artworks : 0)} of artworks carry an art tag`,
    })
  }
  return tiles
})
</script>

<template>
  <div class="grid grid-cols-2 gap-3 lg:grid-cols-4">
    <div v-for="tile in tiles" :key="tile.label" class="bg-card rounded-xl border p-4 shadow-sm">
      <p class="text-muted-foreground text-xs font-medium tracking-wide uppercase">
        {{ tile.label }}
      </p>
      <p class="mt-1 text-2xl font-semibold tabular-nums">{{ tile.value }}</p>
      <p class="text-muted-foreground mt-1 text-xs">{{ tile.note }}</p>
    </div>
  </div>
</template>
