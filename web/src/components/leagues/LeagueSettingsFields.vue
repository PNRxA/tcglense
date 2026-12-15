<script setup lang="ts">
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import DeckFormatField from '@/components/decks/DeckFormatField.vue'
import {
  LEAGUE_NAME_MAX,
  LEAGUE_POD_SIZE_MAX,
  LEAGUE_POD_SIZE_MIN,
  LEAGUE_POINTS_MAX,
  type LeagueSettingsForm,
} from '@/lib/leagues'

// The header fields shared by "New league" and "League settings", so the two can't disagree on
// a bound or a label. The bounds are the API's (`lib/leagues.ts` mirrors them); the browser's
// own validation stops an out-of-range number before the 422.
const form = defineModel<LeagueSettingsForm>({ required: true })

defineProps<{ game: string; idPrefix: string }>()
</script>

<template>
  <div class="space-y-4">
    <div class="space-y-2">
      <Label :for="`${idPrefix}-name`">Name</Label>
      <Input
        :id="`${idPrefix}-name`"
        v-model="form.name"
        required
        :maxlength="LEAGUE_NAME_MAX"
        placeholder="Thursday league"
      />
    </div>

    <div class="space-y-2">
      <Label>Format <span class="text-muted-foreground">(optional)</span></Label>
      <DeckFormatField v-model="form.format" :game="game" />
    </div>

    <div class="grid grid-cols-2 gap-3">
      <div class="space-y-2">
        <Label :for="`${idPrefix}-pod`">Pod size</Label>
        <Input
          :id="`${idPrefix}-pod`"
          v-model.number="form.podSize"
          type="number"
          inputmode="numeric"
          :min="LEAGUE_POD_SIZE_MIN"
          :max="LEAGUE_POD_SIZE_MAX"
          required
        />
      </div>
      <div class="space-y-2">
        <Label :for="`${idPrefix}-life`">Starting life</Label>
        <Input
          :id="`${idPrefix}-life`"
          v-model.number="form.startingLife"
          type="number"
          inputmode="numeric"
          min="1"
          max="9999"
          required
        />
      </div>
    </div>

    <fieldset>
      <legend class="mb-2 text-sm font-medium">Points</legend>
      <div class="grid grid-cols-3 gap-3">
        <div class="space-y-1">
          <Label :for="`${idPrefix}-win`" class="text-muted-foreground text-xs">Win</Label>
          <Input
            :id="`${idPrefix}-win`"
            v-model.number="form.winPoints"
            type="number"
            inputmode="numeric"
            min="0"
            :max="LEAGUE_POINTS_MAX"
            required
          />
        </div>
        <div class="space-y-1">
          <Label :for="`${idPrefix}-draw`" class="text-muted-foreground text-xs">Draw</Label>
          <Input
            :id="`${idPrefix}-draw`"
            v-model.number="form.drawPoints"
            type="number"
            inputmode="numeric"
            min="0"
            :max="LEAGUE_POINTS_MAX"
            required
          />
        </div>
        <div class="space-y-1">
          <Label :for="`${idPrefix}-loss`" class="text-muted-foreground text-xs">Loss</Label>
          <Input
            :id="`${idPrefix}-loss`"
            v-model.number="form.lossPoints"
            type="number"
            inputmode="numeric"
            min="0"
            :max="LEAGUE_POINTS_MAX"
            required
          />
        </div>
      </div>
      <p class="text-muted-foreground mt-2 text-xs">A bye scores as a win.</p>
    </fieldset>
  </div>
</template>
