<script setup lang="ts">
import { computed, ref, useId, watch } from 'vue'
import { Minus, Plus } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import PlaySeatMarkers from '@/components/play/table/PlaySeatMarkers.vue'
import PlayTrackerControls from '@/components/play/table/PlayTrackerControls.vue'
import { usePlayTableContext } from '@/composables/usePlayTable'
import { lifeSetDelta, seatColor } from '@/lib/playTable'
import {
  MAX_COUNTER_NAME,
  MAX_PLAYER_COUNTERS,
  canAddPlayerCounter,
  missingSuggestions,
  normalizeCounterName,
  playerCounterLabel,
  playerCounterRows,
} from '@/lib/playCounters'

// My own totals, beside my board.
//
// Life gets the two full-height tap zones the life counter established — the thing you do a
// hundred times a game needs no aiming — plus a **quick set**, because a table where nobody
// enforces anything is a table where someone occasionally needs to type 43. The set box sends
// a *delta* (the wire has no "set life"), which is the right shape anyway: two people
// adjusting at once then compose instead of clobbering. One delta is bounded by the engine
// (`lifeSetDelta` mirrors it), so a jump it would refuse is caught here with inline words, and
// the box goes back to showing the real total as soon as a set is sent — the patch then
// brings the new one, and a refusal (which the banner reports) leaves the real one showing
// rather than a number that never happened.
//
// A "−" on a total already at zero is disabled: the total floors there, and the engine
// refuses a step that changes nothing. That floor is the **only** bound mirrored on the
// steppers: the far ones (life −999 / 9999, a player counter or commander damage at 9999)
// are left to the engine's refusal, which the error banner reports — a "+" there is not
// disabled. The Set box is the exception, since `lifeSetDelta` checks the life range anyway.
//
// Commander damage is read from the receiving side, one row per opponent: at a table you ask
// "how much has *their* commander hit me for", never "what's my total" — 7 from each of three
// opponents is lethal from none of them.
const props = withDefaults(
  defineProps<{
    /** Fill the container instead of taking the desktop's fixed column (the phone life sheet). */
    full?: boolean
  }>(),
  { full: false },
)

const table = usePlayTableContext()

const seat = computed(() => table.store.mySeat)
// Player counters are free text (the engine bounds them): every one the seat holds is a
// stepper row, the suggestions not yet held are one-tap adds, and "other…" takes any name. A
// counter stepped to zero disappears, which is why the rows are "what I have" rather than a
// fixed list.
const rows = computed(() => (seat.value ? playerCounterRows(seat.value) : []))
const suggestions = computed(() => (seat.value ? missingSuggestions(seat.value) : []))
const canAdd = computed(() => (seat.value ? canAddPlayerCounter(seat.value) : false))
const counterDraft = ref('')

const draft = ref('')
const errorId = useId()
watch(
  () => seat.value?.life,
  (life) => {
    draft.value = life === undefined ? '' : String(life)
  },
  { immediate: true },
)

// Every stepper here goes through one gate: a finished game's totals are a record of how it
// ended, and a stray tap on a phone left on the table shouldn't rewrite it.
function bump(delta: number) {
  if (!table.canAct.value) return
  table.send({ type: 'life', delta })
}

/** What the Set box would send for what is typed — a delta, a reason it can't, or nothing. */
const draftSet = computed(() => {
  const current = seat.value?.life
  return current === undefined ? null : lifeSetDelta(draft.value, current)
})
const draftError = computed(() =>
  draftSet.value && 'error' in draftSet.value ? draftSet.value.error : null,
)

function resyncDraft() {
  const life = seat.value?.life
  draft.value = life === undefined ? '' : String(life)
}

function applyDraft() {
  if (!table.canAct.value) return
  const set = draftSet.value
  if (!set || !('delta' in set)) return
  bump(set.delta)
  // Show the real total again; the patch that applies the set moves it.
  resyncDraft()
}

function bumpCounter(name: string, delta: number) {
  // A "−" at zero changes nothing, and the engine refuses a no-op: never send one.
  if (!table.canAct.value || (delta < 0 && (seat.value?.counters[name] ?? 0) <= 0)) return
  table.playerCounter(name, delta)
}

/** Start tracking a typed-in counter (or step it, if the seat already has one by that name). */
function addOther() {
  const name = normalizeCounterName(counterDraft.value)
  if (!name || !seat.value) return
  const existing = (seat.value.counters[name] ?? 0) > 0
  if (!existing && !canAdd.value) return
  bumpCounter(name, 1)
  counterDraft.value = ''
}

function commanderDamage(fromSeat: number): number {
  return seat.value?.commander_damage[fromSeat] ?? 0
}

function bumpCommanderDamage(fromSeat: number, delta: number) {
  if (!table.canAct.value || (delta < 0 && commanderDamage(fromSeat) <= 0)) return
  table.commanderDamage(fromSeat, delta)
}

const showsCommanderDamage = computed(() => table.store.format === 'commander')
</script>

<template>
  <section
    v-if="seat"
    class="bg-card flex flex-col gap-3 overflow-y-auto rounded-lg border p-2"
    :class="props.full ? 'w-full' : 'w-40 shrink-0 sm:w-44'"
    aria-label="Your totals"
  >
    <div class="flex items-center gap-1.5">
      <span
        class="size-2 shrink-0 rounded-full"
        :style="{ backgroundColor: seatColor(seat.seat_index) }"
        aria-hidden="true"
      />
      <p class="truncate text-sm font-medium">{{ seat.name }}</p>
    </div>

    <div class="flex items-stretch gap-1">
      <Button
        variant="outline"
        size="icon"
        :disabled="!table.canAct.value"
        aria-label="Lose a life"
        @click="bump(-1)"
      >
        <Minus class="size-4" />
      </Button>
      <span
        class="flex-1 text-center text-3xl leading-9 font-semibold tabular-nums"
        :class="seat.life <= 0 ? 'text-destructive' : seat.life <= 5 ? 'text-warning' : ''"
        >{{ seat.life }}</span
      >
      <Button
        variant="outline"
        size="icon"
        :disabled="!table.canAct.value"
        aria-label="Gain a life"
        @click="bump(1)"
      >
        <Plus class="size-4" />
      </Button>
    </div>
    <span class="sr-only" aria-live="polite">{{ seat.name }}: {{ seat.life }} life</span>

    <form class="flex gap-1" @submit.prevent="applyDraft">
      <Input
        v-model="draft"
        class="h-8 text-center"
        inputmode="numeric"
        aria-label="Set life total"
        :aria-invalid="draftError !== null"
        :aria-describedby="draftError ? errorId : undefined"
      />
      <Button
        type="submit"
        variant="outline"
        size="sm"
        :disabled="!table.canAct.value || draftError !== null"
        >Set</Button
      >
    </form>
    <p v-if="draftError" :id="errorId" class="text-destructive -mt-2 text-xs" role="status">
      {{ draftError }}
    </p>

    <!-- What I hold that the whole table sees (the monarch, the initiative, my blessing). -->
    <PlaySeatMarkers :seat="seat" :table="table.store.table" :counters="false" />

    <div class="space-y-1" aria-label="Your counters" role="group">
      <div v-for="row in rows" :key="row.name" class="flex items-center gap-1">
        <span
          class="min-w-0 flex-1 truncate text-xs"
          :class="row.name === 'poison' ? 'text-destructive font-medium' : ''"
          :title="row.label"
          >{{ row.label }}</span
        >
        <Button
          variant="ghost"
          size="icon-sm"
          :disabled="!table.canAct.value || row.value <= 0"
          :aria-label="`Less ${row.label.toLowerCase()}`"
          @click="bumpCounter(row.name, -1)"
        >
          <Minus class="size-3.5" />
        </Button>
        <span class="w-5 text-center text-sm tabular-nums">{{ row.value }}</span>
        <Button
          variant="ghost"
          size="icon-sm"
          :disabled="!table.canAct.value"
          :aria-label="`More ${row.label.toLowerCase()}`"
          @click="bumpCounter(row.name, 1)"
        >
          <Plus class="size-3.5" />
        </Button>
      </div>

      <div v-if="suggestions.length > 0" class="flex flex-wrap gap-1 pt-0.5">
        <Button
          v-for="name in suggestions"
          :key="name"
          variant="outline"
          size="sm"
          class="h-6 px-1.5 text-[0.65rem]"
          :disabled="!table.canAct.value || !canAdd"
          :aria-label="`Add ${playerCounterLabel(name).toLowerCase()}`"
          :data-play-suggest="name"
          @click="bumpCounter(name, 1)"
        >
          <Plus class="size-3" />{{ playerCounterLabel(name) }}
        </Button>
      </div>

      <form class="flex gap-1" @submit.prevent="addOther">
        <Input
          v-model="counterDraft"
          class="h-7 text-xs"
          :maxlength="MAX_COUNTER_NAME"
          placeholder="Other…"
          aria-label="Track another counter"
          :disabled="!table.canAct.value || !canAdd"
        />
        <Button
          type="submit"
          variant="outline"
          size="sm"
          class="h-7 px-2 text-xs"
          :disabled="!table.canAct.value || !canAdd || !normalizeCounterName(counterDraft)"
        >
          Add
        </Button>
      </form>
      <p v-if="!canAdd" class="text-muted-foreground text-[0.6rem]">
        {{ MAX_PLAYER_COUNTERS }} counters at most — step one to zero to make room.
      </p>
    </div>

    <div v-if="showsCommanderDamage && table.store.opponents.length > 0" class="space-y-1">
      <h3 class="text-muted-foreground text-[0.65rem] tracking-wide uppercase">Commander damage</h3>
      <div
        v-for="opponent in table.store.opponents"
        :key="opponent.id"
        class="flex items-center gap-1"
      >
        <span class="min-w-0 flex-1 truncate text-xs">{{ opponent.name }}</span>
        <Button
          variant="ghost"
          size="icon-sm"
          :disabled="!table.canAct.value || commanderDamage(opponent.id) <= 0"
          :aria-label="`Less commander damage from ${opponent.name}`"
          @click="bumpCommanderDamage(opponent.id, -1)"
        >
          <Minus class="size-3.5" />
        </Button>
        <span
          class="w-5 text-center text-sm tabular-nums"
          :class="commanderDamage(opponent.id) >= 21 ? 'text-destructive' : ''"
          >{{ commanderDamage(opponent.id) }}</span
        >
        <Button
          variant="ghost"
          size="icon-sm"
          :disabled="!table.canAct.value"
          :aria-label="`More commander damage from ${opponent.name}`"
          @click="bumpCommanderDamage(opponent.id, 1)"
        >
          <Plus class="size-3.5" />
        </Button>
      </div>
    </div>

    <PlayTrackerControls />
  </section>
</template>
