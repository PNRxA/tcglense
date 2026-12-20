<script setup lang="ts">
import { RouterLink } from 'vue-router'
import BinderCover from '@/components/binders/BinderCover.vue'
import type { Binder } from '@/lib/api'

// One binder on a shelf — the owner's landing or a public profile (`readonly`) — as a link
// to its pages. The cover does the drawing; the tile adds the link and the hover lift.
defineProps<{ binder: Binder; to: string; readonly?: boolean }>()
</script>

<template>
  <RouterLink
    :to="to"
    class="group block rounded-l-md rounded-r-xl outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2"
    :aria-label="`${binder.name} — ${binder.card_count} card${binder.card_count === 1 ? '' : 's'}`"
  >
    <BinderCover
      class="transition duration-200 ease-out group-hover:-translate-y-0.5 group-hover:shadow-lift motion-reduce:transition-none motion-reduce:group-hover:translate-y-0"
      :game="binder.game"
      :name="binder.name"
      :color="binder.color"
      :linked="binder.linked"
      :is-public="binder.is_public"
      :card-count="binder.card_count"
      :value-usd="binder.value_usd"
      :preview="binder.preview"
      :cover-slots="binder.cover_slots"
      :readonly="readonly"
    />
  </RouterLink>
</template>
