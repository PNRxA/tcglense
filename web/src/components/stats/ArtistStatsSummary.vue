<script setup lang="ts">
import { computed } from 'vue'
import type { ArtistStats } from '@/lib/api'
import { coCreditNote, formatShare } from '@/lib/artistStats'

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
      note: coCreditNote(a.multi_artist_printings),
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
// Three tiles (no tag data) take three columns on desktop rather than leaving a hole in four;
// on a phone's two columns the odd last tile spans the row. Static class strings, so
// Tailwind sees every one.
const threeTiles = computed(() => tiles.value.length === 3)
const gridClass = computed(() =>
  threeTiles.value
    ? 'grid grid-cols-2 gap-3 lg:grid-cols-3'
    : 'grid grid-cols-2 gap-3 lg:grid-cols-4',
)
const tileSpan = computed(() => (threeTiles.value ? 'last:col-span-2 lg:last:col-span-1' : ''))
</script>

<template>
  <div :class="gridClass">
    <div
      v-for="tile in tiles"
      :key="tile.label"
      class="bg-card rounded-xl border p-4 shadow-sm"
      :class="tileSpan"
    >
      <p class="text-muted-foreground text-xs font-medium tracking-wide uppercase">
        {{ tile.label }}
      </p>
      <p class="mt-1 text-2xl font-semibold tabular-nums">{{ tile.value }}</p>
      <p class="text-muted-foreground mt-1 text-xs">{{ tile.note }}</p>
    </div>
  </div>
</template>
