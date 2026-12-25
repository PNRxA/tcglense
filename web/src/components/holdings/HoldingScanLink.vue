<script setup lang="ts">
import ScanCardsLink from '@/components/collection/ScanCardsLink.vue'
import type { CardListTarget } from '@/composables/useOwnedCountEditor'

// The scan action in a holdings landing's row: the scanner opened on this list. Icon-only on a
// phone, where its accessible name says the same.
defineProps<{ list: CardListTarget }>()
</script>

<template>
  <ScanCardsLink
    :destination="{ kind: list }"
    variant="default"
    class="h-11 max-md:w-11 md:h-9"
    :aria-label="`Scan cards into your ${list === 'wishlist' ? 'wish list' : 'collection'}`"
  >
    <span class="max-md:hidden">Scan</span>
  </ScanCardsLink>
</template>
