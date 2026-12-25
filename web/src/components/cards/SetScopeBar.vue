<script setup lang="ts">
import { computed } from 'vue'
import { Check, ChevronDown, Layers } from '@lucide/vue'
import { buttonVariants } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { cn } from '@/lib/utils'

// The split button that folds a set's related sub-sets (tokens, promos, decks, …)
// into one listing, plus a picker to drop into any single set in the group. It sits in the
// page's title row, so what it does is spelled out in its tooltip. All the
// grouping derivations come in as props (from useSetGrouping); it emits `toggle`
// (fold in / return to the origin set) and `select` (jump to a specific set).
const props = defineProps<{
  includeRelated: boolean
  isMainSet: boolean
  mainName: string
  relatedCount: number
  setsWord: string
  memberOptions: { code: string; name: string; label: string }[]
  activeSetCode: string | null
  originName: string
}>()

const emit = defineEmits<{ toggle: [on: boolean]; select: [code: string] }>()

const related = computed(() => `${props.relatedCount} related ${props.setsWord}`)
const hint = computed(() => {
  if (props.includeRelated) {
    return props.originName ? `View just ${props.originName}` : `View just this set`
  }
  return props.isMainSet
    ? `List this set with its ${related.value}: tokens, promos, decks and more`
    : `Part of ${props.mainName}: list the whole group together`
})
</script>

<template>
  <div class="flex max-md:[&_button]:min-h-11 max-md:[&_button]:min-w-11">
    <button
      type="button"
      :class="cn(buttonVariants({ variant: 'outline', size: 'sm' }), 'rounded-r-none')"
      :title="hint"
      @click="emit('toggle', !includeRelated)"
    >
      <Layers />
      {{ includeRelated ? 'View just this set' : `View with ${related}` }}
    </button>
    <DropdownMenu>
      <DropdownMenuTrigger as-child>
        <button
          type="button"
          :class="
            cn(buttonVariants({ variant: 'outline', size: 'icon-sm' }), '-ml-px rounded-l-none')
          "
          aria-label="Jump to a set in this group"
        >
          <ChevronDown />
        </button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" class="max-w-64">
        <DropdownMenuLabel>Jump to a set</DropdownMenuLabel>
        <DropdownMenuSeparator />
        <DropdownMenuItem
          v-for="option in memberOptions"
          :key="option.code"
          :title="option.name"
          @select="emit('select', option.code)"
        >
          <span class="min-w-0 truncate">{{ option.label }}</span>
          <Check v-if="option.code === activeSetCode" class="ml-auto shrink-0" />
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  </div>
</template>
