<script setup lang="ts">
import { computed } from 'vue'
import { Sparkles } from '@lucide/vue'
import CardImage from '@/components/cards/CardImage.vue'
import type { CollectionEntry } from '@/lib/api'
import { useDetailModalLink } from '@/composables/useDetailModalLink'

// One sleeve of a binder page. A held printing (one holdings row — never one per physical
// copy) shows its card image through the shared lazy `CardImage` slot, a "×N" chip when more
// than one copy is held, and the foil treatment (a `foil`-token ring + sheen and a foil chip)
// when any copy is foil. An empty sleeve (`entry` null) is just the sleeve. The card links to
// its detail page the way every grid tile does: a plain click opens the detail modal over the
// binder (`useDetailModalLink`), the href stays the real card page for new tabs and crawlers.
const props = defineProps<{ game: string; entry: CollectionEntry | null }>()

const total = computed(() => (props.entry ? props.entry.quantity + props.entry.foil_quantity : 0))
const foil = computed(() => (props.entry?.foil_quantity ?? 0) > 0)
const label = computed(() => {
  const entry = props.entry
  if (!entry) return ''
  const copies = total.value === 1 ? '1 copy' : `${total.value} copies`
  const foils = entry.foil_quantity > 0 ? `, ${entry.foil_quantity} foil` : ''
  return `${entry.card.name} (${entry.card.set_code.toUpperCase()} #${entry.card.collector_number}) — ${copies}${foils}`
})

const { hrefFor, onActivate, warm } = useDetailModalLink()
const href = computed(() => (props.entry ? hrefFor('card', props.game, props.entry.card.id) : ''))
function onClick(event: MouseEvent) {
  if (props.entry) onActivate(event, 'card', props.game, props.entry.card.id)
}
</script>

<template>
  <!-- The sleeve: a faint inset pocket with a glossy top-left sheen, the card seated inside. -->
  <div
    class="bg-muted/50 ring-border/70 relative rounded-[6%_/_4.3%] p-[5%] ring-1 ring-inset"
    data-testid="binder-pocket"
  >
    <a
      v-if="entry"
      :href="href"
      class="group focus-visible:ring-ring relative block rounded-[4.76%_/_3.42%] outline-none focus-visible:ring-2"
      :aria-label="label"
      :title="label"
      @click="onClick"
      @pointerenter="warm('card')"
      @focus="warm('card')"
    >
      <CardImage
        :game="game"
        :id="entry.card.id"
        :name="entry.card.name"
        :has-image="entry.card.has_image"
        size="normal"
        class="transition duration-200 ease-out group-hover:-translate-y-0.5 group-hover:shadow-lift motion-reduce:transition-none motion-reduce:group-hover:translate-y-0"
        :class="foil ? 'ring-foil/80 ring-2' : ''"
      />
      <!-- Foil: a soft gold sheen over the art, in the `foil` token (never a palette class). -->
      <span
        v-if="foil"
        class="from-foil/0 via-foil/25 to-foil/0 pointer-events-none absolute inset-0 rounded-[4.76%_/_3.42%] bg-linear-to-tr mix-blend-soft-light"
        aria-hidden="true"
      />
      <span class="absolute bottom-1.5 left-1.5 flex items-center gap-1" aria-hidden="true">
        <span
          v-if="total > 1"
          class="bg-primary text-primary-foreground rounded-md px-1.5 py-0.5 text-xs font-semibold tabular-nums shadow"
          data-testid="binder-quantity"
          >×{{ total }}</span
        >
        <span
          v-if="foil"
          class="bg-background/90 text-foil border-foil/40 inline-flex items-center gap-0.5 rounded-md border px-1.5 py-0.5 text-xs font-semibold tabular-nums shadow"
          data-testid="binder-foil"
          ><Sparkles class="size-3" />{{ entry.foil_quantity > 1 ? entry.foil_quantity : '' }}</span
        >
      </span>
    </a>
    <!-- An empty sleeve keeps the card's 61:85 footprint so the 3×3 grid never collapses. -->
    <div v-else class="aspect-[61/85]" aria-hidden="true" />
    <!-- The sleeve's plastic: a glossy diagonal over the top-left, above the card. -->
    <span
      class="from-foreground/[0.04] pointer-events-none absolute inset-0 rounded-[6%_/_4.3%] bg-linear-to-br via-transparent to-transparent"
      aria-hidden="true"
    />
  </div>
</template>
