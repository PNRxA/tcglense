<script setup lang="ts">
import { computed, useId } from 'vue'
import { BookOpen, Heart, Layers, Library } from '@lucide/vue'
import { Switch } from '@/components/ui/switch'
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectLabel,
  SelectTrigger,
} from '@/components/ui/select'
import type { Binder, BinderDetail, Deck, DeckDetail } from '@/lib/api'
import {
  formatScanDestination,
  parseScanDestination,
  type ScanDestinationKey,
} from '@/lib/scanDestination'

// Where a scanning session writes — one control for Collection / Wish list / a binder / a deck
// (the game's own, grouped), then the chosen place's sub-options: a binder's "Only fill reserved
// gaps" (when it has gaps) and, for a linked binder, the session's "Also add scanned cards to
// my collection" switch (off by default — the user's explicit yes, never remembered); a deck's
// section. Presentational: the page's session commits the tentative card before a change lands
// (`change` is a request, not a fact), so the select always shows the session's key.
const props = defineProps<{
  destination: ScanDestinationKey
  binders: Binder[]
  decks: Deck[]
  /** The chosen binder's detail (its linked flag and reserved gaps), once loaded. */
  binder?: BinderDetail
  /** The chosen deck's detail (its sections), once loaded. */
  deck?: DeckDetail
  disabled?: boolean
}>()

const emit = defineEmits<{ change: [ScanDestinationKey] }>()

/** `'auto'` (file by card type) or a section id — the deck destination's section. */
const deckSection = defineModel<string>('deckSection', { required: true })
/** The linked binder's session switch. */
const addToCollection = defineModel<boolean>('addToCollection', { required: true })

const baseId = useId()
const gapsId = `${baseId}-gaps`
const addId = `${baseId}-add`
const sectionId = `${baseId}-section`

// The select's value names the place only: a binder's gaps-only flag is a sub-option below.
const selected = computed(() => {
  const k = props.destination
  return k.kind === 'binder' ? `binder:${k.binderId}` : formatScanDestination(k)
})

const current = computed(() => {
  const k = props.destination
  switch (k.kind) {
    case 'collection':
      return { icon: Library, label: 'Collection' }
    case 'wishlist':
      return { icon: Heart, label: 'Wish list' }
    case 'binder':
      return {
        icon: BookOpen,
        label:
          props.binders.find((b) => b.id === k.binderId)?.name ?? props.binder?.name ?? 'Binder',
      }
  }
  return {
    icon: Layers,
    label: props.decks.find((d) => d.id === k.deckId)?.name ?? props.deck?.name ?? 'Deck',
  }
})

function choose(value: unknown) {
  const next = parseScanDestination(String(value))
  if (formatScanDestination(next) === selected.value) return
  emit('change', next)
}

const binderGaps = computed(() =>
  props.destination.kind === 'binder' ? (props.binder?.reserved.length ?? 0) : 0,
)
const gapsOnly = computed(() => props.destination.kind === 'binder' && props.destination.gapsOnly)
// Offered while the binder has gaps — and kept while it is on (a deep link, or the last gap
// just filled), so it can always be turned back off.
const showGaps = computed(() => binderGaps.value > 0 || gapsOnly.value)
const showAddToCollection = computed(
  () => props.destination.kind === 'binder' && props.binder?.linked === true,
)

function setGapsOnly(on: boolean) {
  const k = props.destination
  if (k.kind === 'binder') emit('change', { ...k, gapsOnly: on })
}

const sectionLabel = computed(() => {
  if (deckSection.value === 'auto') return 'Automatic (by card type)'
  return (
    props.deck?.sections.find((s) => String(s.id) === deckSection.value)?.name ?? 'Choose a section'
  )
})
</script>

<template>
  <div class="space-y-2" data-testid="scan-destination-picker">
    <div class="flex flex-wrap items-center gap-x-3 gap-y-1">
      <span class="text-muted-foreground text-sm">Scanning into</span>
      <Select :model-value="selected" :disabled="disabled" @update:model-value="choose">
        <SelectTrigger
          class="min-h-11 max-w-full min-w-0 flex-1 sm:max-w-xs lg:min-h-9"
          aria-label="Where scanned cards go"
        >
          <span class="flex min-w-0 items-center gap-2">
            <component :is="current.icon" class="size-4 shrink-0" aria-hidden="true" />
            <span class="truncate">{{ current.label }}</span>
          </span>
        </SelectTrigger>
        <SelectContent>
          <SelectGroup>
            <SelectItem value="collection" class="min-h-11 lg:min-h-8">Collection</SelectItem>
            <SelectItem value="wishlist" class="min-h-11 lg:min-h-8">Wish list</SelectItem>
          </SelectGroup>
          <SelectGroup v-if="binders.length">
            <SelectLabel>Binders</SelectLabel>
            <SelectItem
              v-for="b in binders"
              :key="`binder-${b.id}`"
              :value="`binder:${b.id}`"
              class="min-h-11 lg:min-h-8"
            >
              {{ b.name }}
            </SelectItem>
          </SelectGroup>
          <SelectGroup v-if="decks.length">
            <SelectLabel>Decks</SelectLabel>
            <SelectItem
              v-for="d in decks"
              :key="`deck-${d.id}`"
              :value="`deck:${d.id}`"
              class="min-h-11 lg:min-h-8"
            >
              {{ d.name }}
            </SelectItem>
          </SelectGroup>
        </SelectContent>
      </Select>
    </div>

    <div v-if="showGaps" class="flex items-center gap-2">
      <Switch
        :id="gapsId"
        :checked="gapsOnly"
        :disabled="disabled"
        aria-label="Only fill reserved gaps"
        @update:checked="setGapsOnly"
      />
      <label :for="gapsId" class="cursor-pointer text-sm select-none">
        Only fill reserved gaps
        <span class="text-muted-foreground tabular-nums">({{ binderGaps }} open)</span>
      </label>
    </div>

    <div v-if="showAddToCollection" class="space-y-0.5">
      <div class="flex items-center gap-2">
        <Switch
          :id="addId"
          :checked="addToCollection"
          :disabled="disabled"
          aria-label="Also add scanned cards to my collection"
          @update:checked="(v: boolean) => (addToCollection = v)"
        />
        <label :for="addId" class="cursor-pointer text-sm select-none">
          Also add scanned cards to my collection
        </label>
      </div>
      <p class="text-muted-foreground pl-13 text-xs">
        {{
          addToCollection
            ? 'Copies your collection doesn’t cover are added to it as they’re placed.'
            : 'Off: a card your collection doesn’t cover asks before it’s added there.'
        }}
      </p>
    </div>

    <div v-if="destination.kind === 'deck'" class="flex flex-wrap items-center gap-x-3 gap-y-1">
      <label :for="sectionId" class="text-muted-foreground text-sm">Section</label>
      <Select v-model="deckSection" :disabled="disabled || !deck">
        <SelectTrigger :id="sectionId" class="min-h-11 min-w-0 flex-1 sm:max-w-xs lg:min-h-9">
          <span class="truncate">{{ sectionLabel }}</span>
        </SelectTrigger>
        <SelectContent>
          <SelectItem value="auto" class="min-h-11 lg:min-h-8">Automatic (by card type)</SelectItem>
          <SelectItem
            v-for="s in deck?.sections ?? []"
            :key="s.id"
            :value="String(s.id)"
            class="min-h-11 lg:min-h-8"
          >
            {{ s.name }}
          </SelectItem>
        </SelectContent>
      </Select>
    </div>
  </div>
</template>
