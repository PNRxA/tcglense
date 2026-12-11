<script setup lang="ts">
import { computed, ref, toRef, watch } from 'vue'
import { Plus, X } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import UpdatingCue from '@/components/cards/UpdatingCue.vue'
import {
  useDeckOddsQuery,
  usePreconOddsQuery,
  usePublicDeckOddsQuery,
} from '@/composables/useDeckAnalysis'
import { useDebounced } from '@/composables/useDebounced'
import { ApiError, type DeckOddsParams, type DeckSection } from '@/lib/api'
import {
  GROUP_KIND_OPTIONS,
  MAX_CONDITION_COUNT,
  MAX_GROUP_NAMES,
  MAX_ODDS_CONDITIONS,
  ROLE_OPTIONS,
  encodeConditions,
  incompleteReason,
  isComplete,
  newCondition,
  percentLabel,
  type OddsConditionDraft,
} from '@/lib/deckOdds'

// Draw odds for **groups** of cards (issue #763): "two or more lands and a ramp piece by
// turn three". The maths is the server's (`GET …/odds`, an exact multivariate
// hypergeometric); this panel is the editor for the question and a reader of the curve the
// answer carries — so moving the parent's cards-seen slider never refetches. It sits inside
// `DeckStats`' draw-probability section and shares its library selection and its slider.
//
// Only complete conditions are sent (`encodeConditions`), so a row still waiting for its
// card or section never turns the panel into an error; with none complete, nothing is asked.
const props = defineProps<{
  game: string
  /** Addressing, fixed at mount and exclusive, exactly as `DeckStats` takes it. */
  deckId?: number
  handle?: string
  preconSlug?: string
  sections: DeckSection[]
  /** The library the parent's checkboxes chose, or `null` for the server's default. */
  librarySectionIds: number[] | null
  /** The library's card names, for the cards group's picker. */
  cardNames: string[]
  /** The parent slider's depth — read off the curve, never sent. */
  cardsSeen: number
}>()

const conditions = ref<OddsConditionDraft[]>([])
// A section renamed or deleted under a draft would be sent by its old name and 422 the
// whole panel; drop the stale name so the row reads "Choose a section." and isn't sent.
watch(
  () => props.sections.map((section) => section.name),
  (names) => {
    for (const condition of conditions.value) {
      if (condition.kind === 'section' && condition.section && !names.includes(condition.section)) {
        condition.section = ''
      }
    }
  },
)
const encoded = computed(() => encodeConditions(conditions.value))
const params = computed<DeckOddsParams>(() => ({
  conditions: encoded.value,
  sections: props.librarySectionIds ?? undefined,
}))
// The odds read is in the server's Analytics rate class (a per-user budget shared with the
// other deck-analysis reads), so the editor's keystrokes and spinner clicks reach the query key
// only once they pause. The cards-seen slider never touches the key, so it stays instant.
const ODDS_DEBOUNCE_MS = 300
const sentParams = useDebounced(() => params.value, ODDS_DEBOUNCE_MS)
// The request names exactly what the editor shows (not mid-debounce). `params` is a fresh
// object on every change and the debounced ref takes that same object, so identity says it.
const settled = computed(() => sentParams.value === params.value)
// Asked only while the editor AND the debounced request both hold a complete condition:
// clearing the last one disables the query at once, never sending an empty question.
const enabled = computed(() => encoded.value !== '' && sentParams.value.conditions !== '')

const game = toRef(props, 'game')
const deckId = computed(() => props.deckId ?? 0)
const handle = computed(() => props.handle ?? '')
const preconSlug = computed(() => props.preconSlug ?? '')
const oddsQuery = props.preconSlug
  ? usePreconOddsQuery(game, preconSlug, sentParams, enabled)
  : props.handle
    ? usePublicDeckOddsQuery(handle, deckId, sentParams, enabled)
    : useDeckOddsQuery(game, deckId, sentParams, enabled)
const odds = computed(() => (enabled.value ? oddsQuery.data.value : undefined))
// Mid-debounce counts as updating: the figure on screen answered an earlier question.
const updating = computed(() => enabled.value && (oddsQuery.isFetching.value || !settled.value))
/** The failure line: the server's own sentence for a refused question (422) or the rate
 * limit (429) — both written for a person — else a generic one. */
const failure = computed(() => {
  if (!enabled.value || !oddsQuery.isError.value) return null
  const error = oddsQuery.error.value
  return error instanceof ApiError && (error.status === 422 || error.status === 429)
    ? error.message
    : "These odds couldn't be worked out."
})

const seenIndex = computed(() =>
  Math.min(Math.max(1, props.cardsSeen), Math.max(1, odds.value?.curve.length ?? 1)),
)
const jointLabel = computed(() => percentLabel(odds.value?.curve[seenIndex.value - 1] ?? 0))

/** Each draft's answer, matched by position among the complete drafts the request sent.
 * Placeholder data (`keepPreviousData`, mid-refetch) answered the *previous* request, whose
 * rows sat in other positions — remove the first row and its answer would land on the next
 * — so no per-row result is read off it until the current request's answer lands. */
function resultFor(condition: OddsConditionDraft) {
  // Likewise mid-debounce: the answer on hand was asked with an earlier set of rows.
  if (!settled.value || oddsQuery.isPlaceholderData.value) return undefined
  const index = conditions.value.filter(isComplete).findIndex((c) => c.id === condition.id)
  return index < 0 ? undefined : odds.value?.conditions[index]
}

function addCondition() {
  if (conditions.value.length < MAX_ODDS_CONDITIONS) conditions.value.push(newCondition())
}
function removeCondition(id: number) {
  conditions.value = conditions.value.filter((condition) => condition.id !== id)
}
function setKind(condition: OddsConditionDraft, kind: OddsConditionDraft['kind']) {
  condition.kind = kind
  // A role's count is a floor, so it takes no upper bound (the server refuses one).
  if (kind === 'role') condition.max = null
}
function addName(condition: OddsConditionDraft, name: string) {
  if (name && !condition.names.includes(name) && condition.names.length < MAX_GROUP_NAMES) {
    condition.names.push(name)
  }
}
function setMin(condition: OddsConditionDraft, raw: string | number) {
  condition.min = clampCount(raw, 0)
  // Keep an upper bound valid rather than leave the row silently incomplete.
  if (condition.max !== null && condition.max < condition.min) condition.max = condition.min
}
function clampCount(raw: string | number, floor: number): number {
  const value = Math.trunc(Number(raw))
  return Number.isFinite(value) ? Math.min(Math.max(value, floor), MAX_CONDITION_COUNT) : floor
}
function setMax(condition: OddsConditionDraft, raw: string | number) {
  condition.max = raw === '' ? null : clampCount(raw, condition.min)
}
</script>

<template>
  <div class="mt-5 space-y-3 border-t pt-4">
    <div class="flex flex-wrap items-center justify-between gap-2">
      <div>
        <h4 class="text-xs font-semibold">Groups of cards</h4>
        <p class="text-muted-foreground text-xs">
          The chance every condition holds at once, e.g. two lands and a ramp piece.
        </p>
      </div>
      <Button
        variant="outline"
        size="sm"
        :disabled="conditions.length >= MAX_ODDS_CONDITIONS"
        @click="addCondition"
      >
        <Plus aria-hidden="true" />
        Add a condition
      </Button>
    </div>

    <ul v-if="conditions.length" class="space-y-3">
      <li v-for="(condition, index) in conditions" :key="condition.id" class="space-y-1.5">
        <div
          class="grid grid-cols-2 items-end gap-2 sm:grid-cols-[8rem_minmax(0,1fr)_4.5rem_4.5rem_auto]"
        >
          <label class="space-y-1 text-xs font-medium">
            <span class="block">Group</span>
            <Select
              :model-value="condition.kind"
              @update:model-value="setKind(condition, $event as OddsConditionDraft['kind'])"
            >
              <SelectTrigger class="w-full" :aria-label="`Group for condition ${index + 1}`">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem
                  v-for="kind in GROUP_KIND_OPTIONS"
                  :key="kind.value"
                  :value="kind.value"
                >
                  {{ kind.label }}
                </SelectItem>
              </SelectContent>
            </Select>
          </label>

          <div class="min-w-0 space-y-1 text-xs font-medium">
            <template v-if="condition.kind === 'role'">
              <span class="block">Role</span>
              <Select v-model="condition.role">
                <SelectTrigger class="w-full" :aria-label="`Role for condition ${index + 1}`">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem v-for="role in ROLE_OPTIONS" :key="role.value" :value="role.value">
                    {{ role.label }}
                  </SelectItem>
                </SelectContent>
              </Select>
            </template>
            <template v-else-if="condition.kind === 'section'">
              <span class="block">Section</span>
              <Select v-model="condition.section">
                <SelectTrigger class="w-full" :aria-label="`Section for condition ${index + 1}`">
                  <SelectValue placeholder="Choose a section" />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem v-for="section in sections" :key="section.id" :value="section.name">
                    {{ section.name }}
                  </SelectItem>
                </SelectContent>
              </Select>
            </template>
            <template v-else-if="condition.kind === 'cards'">
              <span class="block">Cards</span>
              <Select
                :model-value="''"
                :disabled="condition.names.length >= MAX_GROUP_NAMES"
                @update:model-value="addName(condition, String($event ?? ''))"
              >
                <SelectTrigger class="w-full" :aria-label="`Add a card to condition ${index + 1}`">
                  <SelectValue placeholder="Add a card" />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem v-for="name in cardNames" :key="name" :value="name">
                    {{ name }}
                  </SelectItem>
                </SelectContent>
              </Select>
            </template>
            <span v-else class="text-muted-foreground block pb-2.5 font-normal">
              Every land in the library
            </span>
          </div>

          <label class="space-y-1 text-xs font-medium">
            <span class="block">At least</span>
            <Input
              type="number"
              min="0"
              :max="MAX_CONDITION_COUNT"
              :model-value="condition.min"
              @update:model-value="setMin(condition, $event ?? '')"
            />
          </label>
          <label class="space-y-1 text-xs font-medium">
            <span class="block">At most</span>
            <Input
              type="number"
              :min="condition.min"
              :max="MAX_CONDITION_COUNT"
              placeholder="any"
              :disabled="condition.kind === 'role'"
              :model-value="condition.max ?? ''"
              @update:model-value="setMax(condition, $event ?? '')"
            />
          </label>
          <Button
            variant="ghost"
            size="icon"
            :aria-label="`Remove condition ${index + 1}`"
            @click="removeCondition(condition.id)"
          >
            <X aria-hidden="true" />
          </Button>
        </div>

        <ul
          v-if="condition.kind === 'cards' && condition.names.length"
          class="flex flex-wrap gap-1.5"
        >
          <li
            v-for="name in condition.names"
            :key="name"
            class="bg-muted inline-flex items-center gap-1 rounded-sm px-2 py-0.5 text-xs"
          >
            {{ name }}
            <button
              type="button"
              class="text-muted-foreground hover:text-foreground"
              :aria-label="`Remove ${name}`"
              @click="condition.names = condition.names.filter((n) => n !== name)"
            >
              <X class="size-3" aria-hidden="true" />
            </button>
          </li>
        </ul>

        <p v-if="!isComplete(condition)" class="text-muted-foreground text-xs">
          {{ incompleteReason(condition) }}
        </p>
        <p v-else-if="resultFor(condition)" class="text-muted-foreground text-xs">
          Matches
          <span class="text-foreground font-medium tabular-nums">{{
            resultFor(condition)?.copies
          }}</span>
          {{ resultFor(condition)?.copies === 1 ? 'card' : 'cards' }} in the library
          <span
            v-if="resultFor(condition)?.is_floor"
            class="bg-info/15 text-info ml-1 rounded-sm px-1.5 py-0.5 font-medium"
            title="The role reading leaves out cards it is unsure of, so the true count can only be higher."
            >at least</span
          >
          <template v-if="resultFor(condition)?.unmatched_names.length">
            · not in the library: {{ resultFor(condition)?.unmatched_names.join(', ') }}
          </template>
        </p>
      </li>
    </ul>

    <p v-if="failure" class="text-destructive text-xs">{{ failure }}</p>
    <div
      v-else-if="odds"
      class="flex flex-wrap items-center gap-x-4 gap-y-2 transition-opacity"
      :class="{ 'opacity-40': updating }"
      aria-live="polite"
    >
      <div class="bg-primary/10 min-w-24 rounded-md px-4 py-2 text-center">
        <p class="text-primary text-2xl font-semibold tabular-nums">
          {{ odds.is_floor ? '≥ ' : '' }}{{ jointLabel }}
        </p>
        <p class="text-muted-foreground text-xs">all conditions</p>
      </div>
      <p class="text-muted-foreground text-xs">
        In {{ seenIndex }} cards from a <span class="tabular-nums">{{ odds.library_size }}</span
        >-card library.
        <UpdatingCue v-if="updating" />
      </p>
    </div>
    <ul v-if="odds && !failure" class="text-muted-foreground list-disc space-y-0.5 pl-4 text-xs">
      <li v-for="caveat in odds.caveats" :key="caveat">{{ caveat }}</li>
    </ul>
  </div>
</template>
