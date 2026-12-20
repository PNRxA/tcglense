<script setup lang="ts">
import type { HTMLAttributes } from 'vue'
import { DialogClose } from 'reka-ui'
import { X } from '@lucide/vue'
import { cn } from '@/lib/utils'

// The dialog's visible "X". Every dialog needs a close control a touch user can see: on a
// phone (or a folded foldable) a near-full-screen panel leaves almost no overlay to tap and
// there's no Escape key. `class` sizes the hit area per dialog, `iconClass` the glyph.
const props = defineProps<{
  class?: HTMLAttributes['class']
  iconClass?: HTMLAttributes['class']
}>()
</script>

<template>
  <DialogClose
    data-slot="dialog-close"
    aria-label="Close"
    :class="
      cn(
        'text-muted-foreground hover:text-foreground hover:bg-accent focus-visible:ring-ring/50 inline-flex items-center justify-center rounded-md p-1.5 outline-none focus-visible:ring-3',
        props.class,
      )
    "
  >
    <X :class="cn('size-4', props.iconClass)" aria-hidden="true" />
  </DialogClose>
</template>
