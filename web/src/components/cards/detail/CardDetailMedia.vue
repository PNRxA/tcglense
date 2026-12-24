<script setup lang="ts">
import { computed } from 'vue'
import CardImageZoom from '@/components/cards/CardImageZoom.vue'
import { Skeleton } from '@/components/ui/skeleton'
import type { Card } from '@/lib/api'
import { hasFaceImages } from '@/lib/cardFaces'

// The card's image(s): one per face only for layouts with separate face images
// (`lib/cardFaces.ts`), each clickable to enlarge it in a lightbox (issue #53).
//
// In the one-column layout a lone image is capped rather than full-width, so the price is a short
// scroll away; a pair of faces sits two-up there and stacks once it has a column of
// its own, which is too narrow to split.
const props = defineProps<{ game: string; card?: Card }>()

const hasSeparateFaceImages = computed(() => (props.card ? hasFaceImages(props.card) : false))
</script>

<template>
  <Skeleton
    v-if="!card"
    class="mx-auto aspect-[61/85] w-full max-w-72 rounded-[4.76%_/_3.42%] @min-[36rem]/detail:max-w-none"
  />
  <div v-else-if="hasSeparateFaceImages" class="flex gap-4 @min-[36rem]/detail:flex-col">
    <CardImageZoom
      v-for="(face, index) in card.faces"
      :key="index"
      :game="game"
      :id="card.id"
      :name="face.name ?? card.name"
      :face="index"
      class="w-full"
    />
  </div>
  <CardImageZoom
    v-else
    :game="game"
    :id="card.id"
    :name="card.name"
    :has-image="card.has_image"
    class="mx-auto w-full max-w-72 @min-[36rem]/detail:max-w-none"
  />
</template>
