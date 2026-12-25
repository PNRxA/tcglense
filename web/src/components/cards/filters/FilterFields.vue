<script setup lang="ts">
import { computed, ref, useId, type WritableComputedRef } from 'vue'
import { ChevronDown, Eraser } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import { Toggle } from '@/components/ui/toggle'
import TagFilter from '@/components/cards/TagFilter.vue'
import ColorFilter from './ColorFilter.vue'
import RangeFilter from './RangeFilter.vue'
import SelectFilter from './SelectFilter.vue'
import TextFilter from './TextFilter.vue'
import {
  activeFilterCount,
  CARD_FLAG_OPTIONS,
  clearBuilderFilters,
  FORMAT_OPTIONS,
  getArtist,
  getCardFlags,
  getCollectorNumber,
  getFormat,
  getManaValue,
  getOracleText,
  getPower,
  getRarity,
  getSetCode,
  getToughness,
  getType,
  getUsd,
  moreFilterCount,
  RARITY_OPTIONS,
  setArtist,
  setCardFlag,
  setCollectorNumber,
  setFormat,
  setManaValue,
  setOracleText,
  setPower,
  setRarity,
  setSetCode,
  setToughness,
  setType,
  setUsd,
  TYPE_OPTIONS,
} from '@/lib/searchBuilder'

// The point-and-click filter fields (issue #146), shared by the browse pages' filter column
// and the Filters popover. Bound to the very same `q` string the search box edits: each field
// reads its state off the query and writes its own tokens back, so hand-typed syntax and the
// fields stay in sync, and free text / unrelated filters are never disturbed. All the
// query↔control mapping lives in lib/searchBuilder.
const query = defineModel<string>({ required: true })
withDefaults(defineProps<{ game?: string; heading?: 'h2' | 'p' }>(), { game: 'mtg', heading: 'p' })

const activeCount = computed(() => activeFilterCount(query.value))
const moreCount = computed(() => moreFilterCount(query.value))
// Colour, rarity, type and price are always out; the rest folds away, opened at first when
// the query already uses some of it.
const moreOpen = ref(moreCount.value > 0)
const moreId = useId()
const flagsLabelId = useId()

/** One field's value as a writable view over the query. */
function field<T>(
  get: (query: string) => T,
  set: (query: string, value: T) => string,
): WritableComputedRef<T> {
  return computed({
    get: () => get(query.value),
    set: (value) => (query.value = set(query.value, value)),
  })
}
const type = field(getType, setType)
const format = field(getFormat, setFormat)
const usd = field(getUsd, setUsd)
const manaValue = field(getManaValue, setManaValue)
const power = field(getPower, setPower)
const toughness = field(getToughness, setToughness)
const oracleText = field(getOracleText, setOracleText)
const setCode = field(getSetCode, setSetCode)
const artist = field(getArtist, setArtist)
const collectorNumber = field(getCollectorNumber, setCollectorNumber)

// Rarity: a value plus an "and higher" toggle, which means nothing without a rarity.
const rarity = field(getRarity, setRarity)
const rarityValue = computed({
  get: () => rarity.value.value,
  set: (value: string) =>
    (rarity.value = { value, orHigher: value ? rarity.value.orHigher : false }),
})
function toggleOrHigher() {
  if (rarity.value.value) {
    rarity.value = { value: rarity.value.value, orHigher: !rarity.value.orHigher }
  }
}

const cardFlags = computed(() => getCardFlags(query.value))
function toggleCardFlag(flag: string) {
  query.value = setCardFlag(query.value, flag, !cardFlags.value.includes(flag))
}

function clearAll() {
  query.value = clearBuilderFilters(query.value)
}
</script>

<template>
  <div class="space-y-4">
    <div class="flex h-8 items-center justify-between">
      <component :is="heading" class="text-sm font-semibold">Filters</component>
      <Button
        variant="ghost"
        size="sm"
        class="text-muted-foreground -mr-2 gap-1.5 max-md:h-11"
        :disabled="!activeCount"
        @click="clearAll"
      >
        <Eraser class="size-3.5" aria-hidden="true" />
        Clear
      </Button>
    </div>

    <ColorFilter v-model="query" />
    <SelectFilter v-model="rarityValue" label="Rarity" :options="RARITY_OPTIONS">
      <Toggle
        :model-value="rarity.orHigher"
        :disabled="!rarity.value"
        variant="outline"
        size="sm"
        class="shrink-0"
        aria-label="This rarity and higher"
        @update:model-value="toggleOrHigher"
      >
        &amp; up
      </Toggle>
    </SelectFilter>
    <SelectFilter v-model="type" label="Type" :options="TYPE_OPTIONS" />
    <RangeFilter v-model="usd" label="Price (USD)" noun="USD price" :floor="0" :decimals="2" />

    <div class="border-t pt-2">
      <button
        type="button"
        class="hover:text-foreground focus-visible:ring-ring/50 flex min-h-9 w-full items-center gap-2 rounded-md text-left text-sm font-medium outline-none focus-visible:ring-3 max-md:min-h-11"
        :aria-expanded="moreOpen"
        :aria-controls="moreId"
        @click="moreOpen = !moreOpen"
      >
        More filters
        <span v-if="moreCount" class="text-muted-foreground font-normal tabular-nums">
          {{ moreCount }} active
        </span>
        <ChevronDown
          class="text-muted-foreground ml-auto size-4 transition-transform motion-reduce:transition-none"
          :class="moreOpen ? 'rotate-180' : ''"
          aria-hidden="true"
        />
      </button>
      <div v-show="moreOpen" :id="moreId" class="space-y-4 pt-3">
        <TextFilter v-model="oracleText" label="Card text" placeholder="e.g. draw a card" />
        <!-- Function tags (Tagger `otag:` filters: what a card does), beside card text. -->
        <TagFilter v-model="query" :game="game" kind="oracle" />
        <RangeFilter v-model="manaValue" label="Mana value" noun="mana value" :floor="0" />
        <!-- No floor: power and toughness can be negative. -->
        <RangeFilter v-model="power" label="Power" noun="power" />
        <RangeFilter v-model="toughness" label="Toughness" noun="toughness" />
        <SelectFilter v-model="format" label="Legal in" :options="FORMAT_OPTIONS" />
        <div class="flex gap-2">
          <TextFilter v-model="setCode" label="Set" placeholder="mh3" class="w-20 shrink-0" />
          <TextFilter
            v-model="artist"
            label="Artist"
            placeholder="Artist name"
            class="min-w-0 flex-1"
          />
        </div>
        <TagFilter v-model="query" :game="game" kind="art" />
        <TextFilter
          v-model="collectorNumber"
          label="Collector number"
          placeholder="e.g. 234 or 234a"
        />
        <div class="space-y-2">
          <span :id="flagsLabelId" class="block text-sm leading-none font-medium">Flags</span>
          <div class="flex flex-wrap gap-1.5" role="group" :aria-labelledby="flagsLabelId">
            <Toggle
              v-for="option in CARD_FLAG_OPTIONS"
              :key="option.value"
              :model-value="cardFlags.includes(option.value)"
              variant="outline"
              size="sm"
              class="text-xs"
              :aria-label="option.label"
              @update:model-value="toggleCardFlag(option.value)"
            >
              {{ option.label }}
            </Toggle>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>
