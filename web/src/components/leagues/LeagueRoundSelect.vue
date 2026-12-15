<script setup lang="ts">
import { computed } from 'vue'
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from '@/components/ui/select'
import type { LeagueDetail } from '@/lib/api'
import { nextRoundNumber, roundChoices } from '@/lib/leagues'

// Which round a hand-made table or an attached game is filed under: any round so far, or a new
// one after the last.
const props = defineProps<{ detail: LeagueDetail; id?: string }>()
const round = defineModel<number>({ required: true })

const choices = computed(() => roundChoices(props.detail))
const next = computed(() => nextRoundNumber(props.detail))

const model = computed({
  get: () => String(round.value),
  set: (value: string) => (round.value = Number(value)),
})
</script>

<template>
  <Select v-model="model">
    <SelectTrigger :id="id" class="w-full">
      <SelectValue />
    </SelectTrigger>
    <SelectContent>
      <SelectItem v-for="choice in choices" :key="choice" :value="String(choice)">
        Round {{ choice }}{{ choice === next ? ' (new)' : '' }}
      </SelectItem>
    </SelectContent>
  </Select>
</template>
