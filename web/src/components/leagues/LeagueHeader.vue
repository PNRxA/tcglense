<script setup lang="ts">
import { computed } from 'vue'
import { Flag, MoreVertical, RotateCcw, Settings2, Trash2, Trophy } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import type { League } from '@/lib/api'
import { isLeagueFinished, leagueSummary, scoringText } from '@/lib/leagues'

// The league's identity and its lifecycle actions. Settings, finish/reopen and delete all work
// on a finished league (only the roster and matches freeze), so none of them is locked here.
const props = defineProps<{ league: League; busy?: boolean }>()

const emit = defineEmits<{ settings: []; finish: []; reopen: []; delete: [] }>()

const finished = computed(() => isLeagueFinished(props.league))
</script>

<template>
  <header class="mb-6 flex flex-wrap items-start justify-between gap-4">
    <div class="min-w-0">
      <h1 class="flex items-center gap-2 text-2xl font-semibold tracking-tight sm:text-3xl">
        <Trophy class="size-6 shrink-0 sm:size-7" aria-hidden="true" />
        <span class="min-w-0 break-words">{{ league.name }}</span>
        <span
          v-if="finished"
          class="bg-muted text-muted-foreground shrink-0 rounded-full px-2 py-0.5 text-xs font-medium"
        >
          Finished
        </span>
      </h1>
      <p class="text-muted-foreground mt-2 text-sm">
        {{ leagueSummary(league) }} · points {{ scoringText(league) }}
        <span class="sr-only">(win / draw / loss)</span>
      </p>
    </div>

    <div class="flex shrink-0 items-center gap-2">
      <Button v-if="finished" variant="outline" size="sm" :disabled="busy" @click="emit('reopen')">
        <RotateCcw class="size-4" /> Reopen
      </Button>
      <Button v-else variant="outline" size="sm" :disabled="busy" @click="emit('finish')">
        <Flag class="size-4" /> Finish league
      </Button>
      <DropdownMenu>
        <DropdownMenuTrigger as-child>
          <Button variant="ghost" size="icon-sm" aria-label="League options">
            <MoreVertical class="size-4" />
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end">
          <DropdownMenuItem @select="emit('settings')">
            <Settings2 class="size-4" /> Settings
          </DropdownMenuItem>
          <DropdownMenuItem class="text-destructive" @select="emit('delete')">
            <Trash2 class="size-4" /> Delete league
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
    </div>
  </header>
</template>
