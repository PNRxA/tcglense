<script setup lang="ts">
import { CircleHelp } from '@lucide/vue'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import SearchSyntaxHint from './SearchSyntaxHint.vue'

// The syntax hint folded behind a help button inside the search box (CardSearchBox's trailing
// slot), so a browse page spends no row on it.
</script>

<template>
  <Popover>
    <PopoverTrigger as-child>
      <button
        type="button"
        class="text-muted-foreground hover:text-foreground focus-visible:ring-ring/50 flex w-9 items-center justify-center rounded-md outline-none focus-visible:ring-3 max-md:w-11"
        aria-label="Search syntax help"
        title="Search syntax help"
      >
        <CircleHelp class="size-4" aria-hidden="true" />
      </button>
    </PopoverTrigger>
    <PopoverContent align="end" class="w-80 max-w-[calc(100vw-1rem)]">
      <SearchSyntaxHint class="leading-6" />
    </PopoverContent>
  </Popover>
</template>
