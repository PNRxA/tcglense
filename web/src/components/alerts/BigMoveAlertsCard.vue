<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { Check, LoaderCircle, TrendingUp, TriangleAlert } from '@lucide/vue'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Skeleton } from '@/components/ui/skeleton'
import { Switch } from '@/components/ui/switch'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import {
  useAlertChannelsQuery,
  useAlertChannelsSaving,
  useSetAlertChannelsMutation,
} from '@/composables/useAlerts'
import { ApiError } from '@/lib/api'
import {
  BIG_MOVE_DIRECTIONS,
  BIG_MOVE_MIN_PERCENT,
  BIG_MOVE_WINDOWS,
  bigMoveFormFrom,
  bigMoveMaxPercent,
  bigMoveRequest,
  bigMoveSettingsKey,
  hasDeliveryChannel,
  validateBigMove,
  type BigMoveErrors,
  type BigMoveForm,
} from '@/lib/bigMoveAlerts'

// Big-move alerts on the Alerts page: a collection-wide opt-in ("tell me when a card I own
// moves X% over a window"), stored on the same alert-channels row as the channels card but
// saved from here with its own Save — the numeric fields would be awkward to save on change.
// Delivery rides the channels card's saved channels, so a missing one is called out here.

const channelsQuery = useAlertChannelsQuery()
const save = useSetAlertChannelsMutation()
// Either card's save in flight: both resubmit the other's saved fields, so a second save
// started now would be built from the pre-save row and undo the first.
const anySaving = useAlertChannelsSaving()

const saved = computed(() => channelsQuery.data.value)
const form = ref<BigMoveForm | null>(null)

// Re-seed only when the saved big-move settings change — a channels-card save leaves an
// unsaved edit here alone.
watch(
  () => bigMoveSettingsKey(channelsQuery.data.value),
  () => {
    const data = channelsQuery.data.value
    if (data) form.value = bigMoveFormFrom(data)
  },
  { immediate: true },
)

// Only an enabled form is validated — switching off sends just the flag (see `bigMoveRequest`).
const errors = computed<BigMoveErrors>(() =>
  form.value?.enabled ? validateBigMove(form.value) : {},
)
const noChannel = computed(() => !!saved.value && !hasDeliveryChannel(saved.value))

const saveError = ref<string | null>(null)
const savedOk = ref(false)

async function onSave() {
  if (!form.value || !saved.value || anySaving.value) return
  saveError.value = null
  savedOk.value = false
  if (Object.keys(errors.value).length) return
  try {
    const result = await save.mutateAsync(bigMoveRequest(saved.value, form.value))
    // Show what the server stored (it normalises the floor, e.g. "2" → "2.00").
    form.value = bigMoveFormFrom(result)
    savedOk.value = true
  } catch (err) {
    saveError.value =
      err instanceof ApiError && err.status === 422
        ? `Those settings weren't accepted (${err.message}). Check the values above.`
        : err instanceof ApiError
          ? err.message
          : 'Could not save big-move alerts. Please try again.'
  }
}

// "Saved" stays only while the form still matches what was saved (an edit after it clears it).
const dirty = computed(
  () =>
    !!form.value &&
    !!saved.value &&
    JSON.stringify(form.value) !== JSON.stringify(bigMoveFormFrom(saved.value)),
)
</script>

<template>
  <Card id="big-moves" class="scroll-mt-4">
    <CardHeader>
      <CardTitle class="flex items-center gap-2 text-lg">
        <TrendingUp class="size-5" /> Big moves in your collection
      </CardTitle>
      <CardDescription>
        Get notified when a card you own rises or drops by a percentage you choose — no fixed price
        to set per card.
      </CardDescription>
    </CardHeader>
    <CardContent>
      <div v-if="channelsQuery.isPending.value" class="grid gap-3">
        <Skeleton class="h-14 w-full rounded-lg" />
      </div>
      <p v-else-if="!form" class="text-destructive rounded-lg border p-4 text-sm" role="alert">
        Could not load your alert settings. Please try again.
      </p>
      <form v-else class="grid gap-4" novalidate @submit.prevent="onSave">
        <!-- Locked while this card saves: the save re-seeds the form, so an edit made meanwhile
             would be lost. -->
        <fieldset :disabled="save.isPending.value" class="grid min-w-0 gap-4">
          <div class="space-y-2 rounded-lg border p-3">
            <div class="flex items-center justify-between gap-4">
              <div class="space-y-0.5">
                <Label for="big-move-enabled" class="font-medium">Alert me about big moves</Label>
                <p class="text-muted-foreground text-xs">Checks every card in your collection.</p>
              </div>
              <Switch
                id="big-move-enabled"
                :checked="form.enabled"
                :aria-describedby="
                  form.enabled && noChannel ? 'big-move-channel-warning' : undefined
                "
                @update:checked="form.enabled = $event"
              />
            </div>
            <p
              v-if="form.enabled && noChannel"
              id="big-move-channel-warning"
              class="text-warning flex items-start gap-1.5 text-xs"
              role="status"
            >
              <TriangleAlert class="mt-0.5 size-3.5 shrink-0" />
              <span>
                No delivery channel is set up, so these alerts can't reach you yet. Add and save
                Discord, Telegram or email under Notification channels.
              </span>
            </p>
          </div>

          <div v-if="form.enabled" class="grid gap-4 sm:grid-cols-2">
            <div class="space-y-1.5">
              <Label for="big-move-percent">Moves by at least</Label>
              <div class="relative">
                <Input
                  id="big-move-percent"
                  v-model="form.percent"
                  inputmode="numeric"
                  autocomplete="off"
                  class="pr-8"
                  :aria-invalid="errors.percent ? 'true' : undefined"
                  :aria-describedby="errors.percent ? 'big-move-percent-error' : undefined"
                />
                <span
                  class="text-muted-foreground pointer-events-none absolute inset-y-0 right-3 flex items-center text-sm"
                  aria-hidden="true"
                  >%</span
                >
              </div>
              <p v-if="errors.percent" id="big-move-percent-error" class="text-destructive text-xs">
                {{ errors.percent }}
              </p>
              <p v-else class="text-muted-foreground text-xs">
                {{ BIG_MOVE_MIN_PERCENT }}–{{ bigMoveMaxPercent(form.direction) }}%.
              </p>
            </div>
            <div class="space-y-1.5">
              <Label for="big-move-window">Over</Label>
              <Select v-model="form.windowDays">
                <SelectTrigger id="big-move-window" class="w-full"><SelectValue /></SelectTrigger>
                <SelectContent>
                  <SelectItem v-for="w in BIG_MOVE_WINDOWS" :key="w.value" :value="w.value">
                    {{ w.label }}
                  </SelectItem>
                </SelectContent>
              </Select>
            </div>
            <div class="space-y-1.5">
              <Label for="big-move-direction">When the price</Label>
              <Select v-model="form.direction">
                <SelectTrigger id="big-move-direction" class="w-full"
                  ><SelectValue
                /></SelectTrigger>
                <SelectContent>
                  <SelectItem v-for="d in BIG_MOVE_DIRECTIONS" :key="d.value" :value="d.value">
                    {{ d.label }}
                  </SelectItem>
                </SelectContent>
              </Select>
            </div>
            <div class="space-y-1.5">
              <Label for="big-move-min-price">Minimum price (USD)</Label>
              <div class="relative">
                <span
                  class="text-muted-foreground pointer-events-none absolute inset-y-0 left-3 flex items-center text-sm"
                  aria-hidden="true"
                  >$</span
                >
                <Input
                  id="big-move-min-price"
                  v-model="form.minPrice"
                  inputmode="decimal"
                  placeholder="e.g. 1.00"
                  autocomplete="off"
                  class="pl-7"
                  :aria-invalid="errors.minPrice ? 'true' : undefined"
                  aria-describedby="big-move-min-price-hint"
                />
              </div>
              <p
                id="big-move-min-price-hint"
                :class="['text-xs', errors.minPrice ? 'text-destructive' : 'text-muted-foreground']"
              >
                {{
                  errors.minPrice ??
                  'Ignores a move unless the card is worth this, before or after.'
                }}
              </p>
            </div>
          </div>

          <p class="text-muted-foreground text-xs">
            Several movers arrive as one digest per check, over your channels above. Each card and
            finish alerts at most once per window. Only singles in your collection count — not your
            wish list or sealed products.
          </p>
        </fieldset>

        <p v-if="saveError" class="text-destructive flex items-start gap-1.5 text-sm" role="alert">
          <TriangleAlert class="mt-0.5 size-4 shrink-0" />
          <span>{{ saveError }}</span>
        </p>
        <p
          v-else-if="savedOk && !dirty"
          class="text-success flex items-center gap-1.5 text-sm"
          role="status"
        >
          <Check class="size-4" /> Big-move alerts saved.
        </p>

        <div>
          <Button type="submit" :disabled="anySaving">
            <LoaderCircle v-if="save.isPending.value" class="animate-spin" />
            Save big-move alerts
          </Button>
        </div>
      </form>
    </CardContent>
  </Card>
</template>
