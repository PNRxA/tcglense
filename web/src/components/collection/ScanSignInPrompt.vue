<script setup lang="ts">
import { computed } from 'vue'
import { ScanLine } from '@lucide/vue'
import { RouterLink, useRoute } from 'vue-router'
import AssistantAddCard from '@/components/assistant/AssistantAddCard.vue'
import { buttonVariants } from '@/components/ui/button'
import { useMcpEnabled } from '@/composables/usePublicConfig'
import { CONNECTED_APPS_PATH } from '@/lib/oauthConsent'

// The signed-out scan page: CollectionSignInPrompt's treatment (both links carry the full path,
// so a `?to=` destination survives signing in), with the assistant route beside it where the
// deployment serves MCP. Static: nothing here may load the scanner or ask for the camera.
const route = useRoute()
const mcpEnabled = useMcpEnabled()
const loginTo = computed(() => ({ path: '/login', query: { redirect: route.fullPath } }))
const registerTo = computed(() => ({ path: '/register', query: { redirect: route.fullPath } }))
const connectTo = { path: '/register', query: { redirect: CONNECTED_APPS_PATH } }
</script>

<template>
  <div
    class="mx-auto grid max-w-md gap-10 py-10 sm:py-16"
    :class="mcpEnabled ? 'lg:max-w-4xl lg:grid-cols-2 lg:items-center lg:gap-14' : ''"
  >
    <div class="text-center">
      <div class="bg-muted mx-auto flex size-12 items-center justify-center rounded-lg">
        <ScanLine class="size-6" aria-hidden="true" />
      </div>
      <h1 class="mt-4 text-2xl font-semibold tracking-tight">Sign in to scan cards</h1>
      <p class="text-muted-foreground mt-2 text-pretty">
        Hold a card up to your camera, confirm the exact printing, and it goes into your collection,
        wish list, a binder or a deck. Your photos never leave your device. Sign in or create a free
        account to start scanning.
      </p>
      <div class="mt-6 flex justify-center gap-3">
        <RouterLink :to="loginTo" :class="buttonVariants({ variant: 'default' })">
          Sign in
        </RouterLink>
        <RouterLink :to="registerTo" :class="buttonVariants({ variant: 'outline' })">
          Create account
        </RouterLink>
      </div>
    </div>
    <AssistantAddCard v-if="mcpEnabled" :to="connectTo" link-label="Sign up to connect" />
  </div>
</template>
