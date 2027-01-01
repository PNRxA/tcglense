<script setup lang="ts">
import { ImageOff } from '@lucide/vue'
import { useImageLoad } from '@/composables/useImageLoad'
import { cardImageUrl } from '@/lib/api'

// One card's art crop (the front face's, for a card with several) — the very picture a custom
// token prints. Decorative: whatever holds it names the card.
const props = defineProps<{ game: string; cardId: string }>()
const { el, loaded, failed, onLoad, onError } = useImageLoad(() => props.cardId)
</script>

<template>
  <span class="bg-muted relative block aspect-[4/3] overflow-hidden rounded-md">
    <img
      v-if="!failed"
      ref="el"
      :src="cardImageUrl(game, cardId, 'art_crop')"
      alt=""
      loading="lazy"
      class="size-full object-cover transition-opacity motion-reduce:transition-none"
      :class="loaded ? 'opacity-100' : 'opacity-0'"
      @load="onLoad"
      @error="onError"
    />
    <span
      v-else
      class="text-muted-foreground absolute inset-0 flex items-center justify-center"
      aria-hidden="true"
    >
      <ImageOff class="size-5 opacity-50" />
    </span>
  </span>
</template>
