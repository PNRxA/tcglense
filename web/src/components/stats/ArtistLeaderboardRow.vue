<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { ImageOff } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import CardImage from '@/components/cards/CardImage.vue'
import type { ArtistRow, SignatureTag } from '@/lib/api'
import {
  artTagCardsQuery,
  artistCardsQuery,
  cardSearchLink,
  countOf,
  formatLift,
  formatShare,
  yearSpan,
} from '@/lib/artistStats'

// One artist on the leaderboard: their rank, name (a card search for their printings), the
// two counts, active years, the artwork printed most (shown through its earliest printing),
// and their signature art tags — each a card search for that subject. The tag line has three
// honest states: tags not loaded (the page says so once; nothing here), too few tagged
// artworks to judge (`signature_tags: null`), or nothing standing out (`[]`).
const props = defineProps<{
  game: string
  rank: number
  artist: ArtistRow
  minArtworks: number
  tagsLoaded: boolean
}>()

const artistLink = computed(() => cardSearchLink(props.game, artistCardsQuery(props.artist.name)))
const years = computed(() => yearSpan(props.artist.first_year, props.artist.last_year))
const top = computed(() => props.artist.top_artwork)
const topLink = computed(() =>
  top.value ? `/cards/${props.game}/cards/${encodeURIComponent(top.value.card_id)}` : null,
)
// A "most printed" artwork only says something when it was printed more than once.
const showTop = computed(() => (top.value?.printings ?? 0) > 1)
// A 40px thumbnail can't hold `CardImage`'s named placeholder (the name clips mid-word), so
// with no image — or one that fails to load — the row shows a plain muted frame instead.
const imageFailed = ref(false)
watch(
  () => top.value?.card_id,
  () => (imageFailed.value = false),
)
const showImage = computed(() => !!top.value?.has_image && !imageFailed.value)
const tagLink = (tag: SignatureTag) => cardSearchLink(props.game, artTagCardsQuery(tag.slug))
const tagTitle = (tag: SignatureTag) =>
  `${tag.artworks} of ${countOf(props.artist.tagged_artworks ?? 0, 'tagged artwork')} ` +
  `(${formatShare(tag.share)}) vs ${formatShare(tag.catalog_share)} of all tagged art`
</script>

<template>
  <li class="flex gap-3 py-3">
    <span
      class="text-muted-foreground w-6 shrink-0 pt-0.5 text-right text-sm font-medium tabular-nums"
    >
      {{ rank }}
    </span>
    <RouterLink
      v-if="top && topLink"
      :to="topLink"
      class="w-10 shrink-0"
      :title="top.name"
      :aria-label="top.name"
    >
      <CardImage
        v-if="showImage"
        :game="game"
        :id="top.card_id"
        :name="top.name"
        size="small"
        @error="imageFailed = true"
      />
      <div
        v-else
        class="bg-muted text-muted-foreground flex aspect-[61/85] items-center justify-center rounded-[4.76%_/_3.42%]"
        data-testid="thumb-placeholder"
      >
        <ImageOff class="size-4 opacity-60" aria-hidden="true" />
      </div>
    </RouterLink>
    <div v-else class="bg-muted aspect-[61/85] w-10 shrink-0 rounded-[4.76%_/_3.42%]" />
    <div class="min-w-0 flex-1">
      <div class="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1">
        <RouterLink
          :to="artistLink"
          class="min-w-0 truncate font-medium hover:underline"
          :title="`Search the cards ${artist.name} is credited on`"
        >
          {{ artist.name }}
        </RouterLink>
        <dl class="text-muted-foreground flex shrink-0 gap-3 text-xs tabular-nums">
          <div class="flex gap-1">
            <dt class="sr-only">Printings</dt>
            <dd>
              <span class="text-foreground font-semibold">{{
                artist.printings.toLocaleString()
              }}</span>
              {{ artist.printings === 1 ? 'printing' : 'printings' }}
            </dd>
          </div>
          <div class="flex gap-1">
            <dt class="sr-only">Artworks</dt>
            <dd>
              <span class="text-foreground font-semibold">{{
                artist.illustrations.toLocaleString()
              }}</span>
              {{ artist.illustrations === 1 ? 'artwork' : 'artworks' }}
            </dd>
          </div>
          <div class="flex gap-1">
            <dt class="sr-only">Active</dt>
            <dd>{{ years }}</dd>
          </div>
        </dl>
      </div>
      <p v-if="top && topLink && showTop" class="text-muted-foreground mt-0.5 truncate text-xs">
        Most printed:
        <RouterLink :to="topLink" class="text-foreground hover:underline">{{
          top.name
        }}</RouterLink>
        <span class="tabular-nums"> × {{ top.printings }}</span>
      </p>
      <div v-if="tagsLoaded" class="mt-1.5 flex flex-wrap items-center gap-1">
        <template v-if="artist.signature_tags?.length">
          <RouterLink
            v-for="tag in artist.signature_tags"
            :key="tag.slug"
            :to="tagLink(tag)"
            :title="tagTitle(tag)"
            class="bg-info/15 text-info hover:bg-info/25 inline-flex items-center gap-1 rounded-md px-1.5 py-0.5 text-xs font-medium"
          >
            {{ tag.label }}
            <span class="tabular-nums opacity-80">{{ formatLift(tag.lift) }}</span>
          </RouterLink>
        </template>
        <span v-else-if="artist.signature_tags" class="text-muted-foreground text-xs">
          No art tag stands out.
        </span>
        <span v-else class="text-muted-foreground text-xs">
          Too few tagged artworks ({{ artist.tagged_artworks ?? 0 }} of the
          {{ minArtworks }} needed) for signature tags.
        </span>
      </div>
    </div>
  </li>
</template>
