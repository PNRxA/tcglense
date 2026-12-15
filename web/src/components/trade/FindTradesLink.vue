<script setup lang="ts">
import { toRef } from 'vue'
import { RouterLink } from 'vue-router'
import { ArrowLeftRight } from '@lucide/vue'
import { buttonVariants } from '@/components/ui/button'
import { useCanFindTrades } from '@/composables/useCanFindTrades'
import { tradePath } from '@/lib/trade'

// "Find trades" on someone else's public profile or collection: straight to the trade matcher
// with their handle filled in. Hidden on your own (once the session is known, so it never
// flashes there); a signed-out visitor sees it and the route's `requiresAuth` takes them
// through login and back.
const props = defineProps<{ game: string; handle: string; label?: string }>()
const visible = useCanFindTrades(toRef(props, 'handle'))
</script>

<template>
  <RouterLink
    v-if="visible"
    :to="tradePath(game, handle)"
    :class="buttonVariants({ variant: 'outline', size: 'sm' })"
    data-testid="find-trades"
  >
    <ArrowLeftRight aria-hidden="true" />
    {{ label ?? 'Find trades' }}
  </RouterLink>
</template>
