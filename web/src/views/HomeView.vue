<script setup lang="ts">
import { computed, watchEffect } from 'vue'
import HomeDashboard from '@/components/home/HomeDashboard.vue'
import HomeLanding from '@/components/home/HomeLanding.vue'
import { homePageMeta, pageMetaOptions } from '@/lib/pageMeta'
import { persistedBoolRef } from '@/lib/persistedRef'
import { usePageMeta } from '@/lib/seo'
import { useAuthStore } from '@/stores/auth'

// `/` is two pages: the signed-in dashboard and the signed-out landing. This only picks one.
//
// The description + canonical are the landing's — lib/pageMeta.ts, which the API mirrors when
// it serves `/`'s HTML.
usePageMeta(pageMetaOptions(homePageMeta))

// A public route paints before the session restore settles, so the first paint is a guess: what
// this browser was the last time it opened Home. A returning user then gets the dashboard's
// loading state (its reads wait for the session) and never the marketing page; everyone else,
// crawlers included, gets the landing at once. A wrong guess corrects itself on resolve. A
// restore that failed without an answer (offline, a 5xx) teaches it nothing.
const auth = useAuthStore()
const wasSignedIn = persistedBoolRef('tcglense_home_signed_in', false)
watchEffect(() => {
  if (auth.isAuthenticated) wasSignedIn.value = true
  else if (auth.sessionResolved && !auth.restoreRecoverable) wasSignedIn.value = false
})
const showDashboard = computed(
  () => auth.isAuthenticated || (!auth.sessionResolved && wasSignedIn.value),
)
</script>

<template>
  <HomeDashboard v-if="showDashboard" />
  <HomeLanding v-else />
</template>
