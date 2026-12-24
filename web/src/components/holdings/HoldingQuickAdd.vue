<script setup lang="ts">
import { ref } from 'vue'
import { ChevronDown, Layers, Package } from '@lucide/vue'
import QuickAddBox from '@/components/collection/QuickAddBox.vue'
import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import type { CardListTarget } from '@/composables/useOwnedCountEditor'

// The holdings landings' one quick-add control: a kind picker (card or sealed product) joined to
// QuickAddBox. That box fixes its `kind` at setup (it creates only that kind's queries), so a
// switch remounts it.
defineProps<{ game: string; list: CardListTarget }>()

type Kind = 'card' | 'product'
const KINDS = [
  { value: 'card', label: 'Card', icon: Layers, placeholder: 'Add a card' },
  { value: 'product', label: 'Sealed product', icon: Package, placeholder: 'Add sealed' },
] as const
const kind = ref<Kind>('card')
const current = () => KINDS.find((option) => option.value === kind.value)!
function pickKind(value: string | undefined) {
  if (value === 'card' || value === 'product') kind.value = value
}
</script>

<template>
  <div class="flex min-w-0">
    <DropdownMenu>
      <DropdownMenuTrigger as-child>
        <Button
          variant="outline"
          class="h-11 w-13 gap-1 rounded-r-none border-r-0 px-0 has-[>svg]:px-0 focus-visible:z-10 md:h-9"
          :aria-label="`Quick add: ${current().label}. Change what to add`"
          :title="current().label"
        >
          <component :is="current().icon" />
          <ChevronDown class="size-3.5 opacity-60" />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start">
        <DropdownMenuLabel>Quick add a</DropdownMenuLabel>
        <DropdownMenuRadioGroup :model-value="kind" @update:model-value="pickKind">
          <DropdownMenuRadioItem v-for="option in KINDS" :key="option.value" :value="option.value">
            <component :is="option.icon" />
            {{ option.label }}
          </DropdownMenuRadioItem>
        </DropdownMenuRadioGroup>
      </DropdownMenuContent>
    </DropdownMenu>
    <!-- On a phone the list spans the page, not the narrow box: it starts back at the picker's
         left edge (its w-13). -->
    <QuickAddBox
      :key="kind"
      :game="game"
      :list="list"
      :kind="kind"
      :placeholder="current().placeholder"
      class="min-w-0 flex-1 [&_input]:h-11 [&_input]:rounded-l-none md:[&_input]:h-9"
      list-class="-left-13 w-[calc(100vw-2rem)] sm:w-[calc(100%+3.25rem)] sm:min-w-88"
    />
  </div>
</template>
