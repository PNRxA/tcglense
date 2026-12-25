<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import ScanSignInPrompt from '@/components/collection/ScanSignInPrompt.vue'
import ScanWorkspace from '@/components/collection/ScanWorkspace.vue'
import { Skeleton } from '@/components/ui/skeleton'
import { usePublicConfigQuery } from '@/composables/usePublicConfig'
import { usePageMeta } from '@/lib/seo'
import { useAuthStore } from '@/stores/auth'

// `/scan` is public, like the other library pages: signed out it explains scanning in place of
// bouncing to login. This only picks the page. Mounting ScanWorkspace is what starts the
// scanner (its OpenCV download begins at setup), so it waits until there is a session.
usePageMeta({ title: 'Scan cards', canonicalPath: '/scan', noindex: true })

const auth = useAuthStore()

// Latched for this visit: a session that expires mid-scan must not unmount the workspace, whose
// tentative card is not saved yet (it stays on screen to retry after signing back in).
const scanning = ref(auth.isAuthenticated)
watch(
  () => auth.isAuthenticated,
  (signedIn) => {
    if (signedIn) scanning.value = true
  },
)

// The signed-out page has two layouts (with the assistant card and without), so it waits for the
// config that decides; an offline-paused read doesn't hold it. Not `isLoading`: the prompt reads
// the config too, and its mount refetches a failed one, which would swap the prompt out again.
const config = usePublicConfigQuery()
const signedOut = computed(
  () => auth.sessionResolved && (config.isFetched.value || config.isPaused.value),
)
</script>

<template>
  <ScanWorkspace v-if="scanning" />
  <div v-else class="mx-auto max-w-page px-4 pt-4 pb-10 sm:pt-6">
    <ScanSignInPrompt v-if="signedOut" />
    <div v-else role="status">
      <span class="sr-only">Loading…</span>
      <Skeleton class="h-8 w-40 md:h-9" />
      <Skeleton class="mt-3 h-5 w-full max-w-lg" />
      <Skeleton class="mt-4 h-72 w-full rounded-xl sm:max-w-md" />
    </div>
  </div>
</template>
