<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import { Check, Loader2 } from '@lucide/vue'
import CardImage from '@/components/cards/CardImage.vue'
import { Button } from '@/components/ui/button'
import type { DraftCardView } from '@/lib/api'

// The pack in front of you. Picking is select-then-confirm: the first press on a card selects
// it, a second press on the same card (or the "Pick" button) takes it — the same two steps for
// a mouse (a double click), a keyboard (Enter twice) and a thumb (two taps), so one stray tap
// never spends a pick. Everything is inert while a pick is in flight — `aria-disabled` plus a
// guard, never the native `disabled`, which would blur the focused card mid-pick.
//
// Focus survives the pick: the next pack renders as new buttons, which would drop a keyboard
// or screen-reader user on <body> every pick, so a pick made from inside the grid puts focus on
// the new pack's first card (its heading once the pack is empty).
const props = defineProps<{
  game: string
  pack: DraftCardView[]
  selected: number | null
  busy?: boolean
}>()
const emit = defineEmits<{ select: [index: number]; pick: [index: number] }>()

const chosen = computed(() =>
  props.selected === null ? null : (props.pack[props.selected] ?? null),
)

const section = ref<HTMLElement | null>(null)
const heading = ref<HTMLElement | null>(null)
/** Set when a pick is made with focus inside the grid; the next pack takes the focus back. */
let refocus = false

function pickAt(index: number) {
  if (props.busy) return
  refocus = section.value?.contains(document.activeElement) ?? false
  emit('pick', index)
}

function press(index: number) {
  if (props.busy) return
  if (props.selected === index) pickAt(index)
  else emit('select', index)
}

watch(
  () => props.pack,
  async () => {
    if (!refocus) return
    refocus = false
    await nextTick()
    const first = section.value?.querySelector<HTMLElement>('[data-pack-card]')
    ;(first ?? heading.value)?.focus()
  },
)

function label(view: DraftCardView, index: number): string {
  const foil = view.foil ? ', foil' : ''
  return props.selected === index
    ? `${view.card.name}${foil} — selected, press again to pick`
    : `${view.card.name}${foil}`
}
</script>

<template>
  <section ref="section" aria-labelledby="draft-pack-heading" :aria-busy="busy || undefined">
    <div class="mb-2 flex flex-wrap items-baseline justify-between gap-2">
      <h2
        id="draft-pack-heading"
        ref="heading"
        tabindex="-1"
        class="text-sm font-medium outline-none"
      >
        Your pack <span class="text-muted-foreground font-normal">· {{ pack.length }} cards</span>
      </h2>
      <p class="text-muted-foreground text-xs">Tap a card to select it, again to pick it.</p>
    </div>

    <ul
      class="grid grid-cols-3 gap-2 pt-1 transition-opacity sm:grid-cols-4 sm:gap-3 lg:grid-cols-5"
      :class="{ 'opacity-60': busy }"
    >
      <li v-for="(view, index) in pack" :key="`${view.card.id}-${index}`">
        <button
          type="button"
          class="focus-visible:ring-ring relative block w-full rounded-[4.76%_/_3.42%] outline-none focus-visible:ring-2 focus-visible:ring-offset-2 aria-disabled:cursor-wait"
          :class="
            selected === index
              ? 'ring-primary ring-offset-background -translate-y-1 ring-3 ring-offset-2'
              : 'hover:-translate-y-0.5'
          "
          :aria-pressed="selected === index"
          :aria-label="label(view, index)"
          :aria-disabled="busy || undefined"
          data-pack-card
          :data-testid="`draft-pack-card-${index}`"
          @click="press(index)"
        >
          <CardImage
            :game="game"
            :id="view.card.id"
            :name="view.card.name"
            :has-image="view.card.has_image"
            size="normal"
          />
          <span
            v-if="view.foil"
            class="bg-background/90 absolute top-1.5 left-1.5 rounded shadow-sm"
            aria-hidden="true"
          >
            <span
              class="bg-foil/15 text-foil block rounded px-1 py-0.5 text-[0.6rem] font-semibold tracking-wide uppercase"
              >Foil</span
            >
          </span>
          <span
            v-if="selected === index"
            class="bg-primary text-primary-foreground absolute top-1.5 right-1.5 rounded-full p-1 shadow"
            aria-hidden="true"
          >
            <Check class="size-3.5" />
          </span>
        </button>
      </li>
    </ul>

    <!-- The confirm bar: sticky at the bottom on a phone, so the button is under the thumb
      whichever card in a long pack was selected. -->
    <div
      class="bg-background/95 sticky bottom-0 z-10 -mx-4 mt-3 flex items-center gap-3 border-t px-4 py-3 backdrop-blur sm:static sm:mx-0 sm:border-0 sm:bg-transparent sm:p-0 sm:backdrop-blur-none"
    >
      <p class="text-muted-foreground min-w-0 flex-1 truncate text-sm">
        <template v-if="chosen">
          Selected: <span class="text-foreground font-medium">{{ chosen.card.name }}</span>
        </template>
        <template v-else>Nothing selected yet.</template>
      </p>
      <Button
        type="button"
        :disabled="selected === null"
        :aria-disabled="busy || undefined"
        data-testid="draft-pick-button"
        @click="selected !== null && pickAt(selected)"
      >
        <Loader2 v-if="busy" class="size-4 animate-spin" aria-hidden="true" />
        {{ busy ? 'Picking…' : 'Pick' }}
      </Button>
    </div>
  </section>
</template>
