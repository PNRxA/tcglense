<script setup lang="ts">
import { computed } from 'vue'
import { RouterLink } from 'vue-router'
import { ScanLine } from '@lucide/vue'
import { buttonVariants } from '@/components/ui/button'
import { scanRoute, type ScanDestinationKey } from '@/lib/scanDestination'

// "Scan cards with your camera" into one place: the scan page opened on that destination
// (`lib/scanDestination` builds the `?to=` key — never a hand-typed query). The collection and
// wish list landings and the owner's binder page all link through this; the label is the slot.
const props = withDefaults(
  defineProps<{ destination: ScanDestinationKey; variant?: 'default' | 'outline' | 'ghost' }>(),
  { variant: 'outline' },
)
const to = computed(() => scanRoute(props.destination))
</script>

<template>
  <RouterLink :to="to" :class="buttonVariants({ variant, size: 'sm' })" data-testid="scan-link">
    <ScanLine />
    <slot>Scan cards with your camera</slot>
  </RouterLink>
</template>
