<script setup lang="ts">
import { computed } from 'vue'
import { RouterLink } from 'vue-router'
import { ArrowLeftRight } from '@lucide/vue'
import { buttonVariants } from '@/components/ui/button'
import { tradePath } from '@/lib/trade'
import { useAuthStore } from '@/stores/auth'

// "Find trades" on someone else's public profile or collection: straight to the trade matcher
// with their handle filled in. Hidden on your own (once the session is known, so it never
// flashes there); a signed-out visitor sees it and the route's `requiresAuth` takes them
// through login and back.
const props = defineProps<{ game: string; handle: string; label?: string }>()
const auth = useAuthStore()

const own = computed(
  () => !!auth.user?.handle && auth.user.handle.toLowerCase() === props.handle.toLowerCase(),
)
const visible = computed(() => auth.sessionResolved && !own.value)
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
