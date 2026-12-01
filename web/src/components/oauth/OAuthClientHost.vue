<script setup lang="ts">
import { Globe, Laptop } from '@lucide/vue'
import type { OAuthClientSummary } from '@/lib/api/generated'

// Where the consent page would send the browser back to: the host the server computed from
// the client's verified redirect URI (never parsed here), flagged when it is an app on the
// user's own machine. Shared by the consent card and the client-error card
// (views/OAuthAuthorizeView.vue); the caller supplies the caption and the advice under it,
// which gets `loopback` so it can word an app on this device differently.

defineProps<{ client: OAuthClientSummary; label: string }>()
defineSlots<{ default(props: { loopback: boolean }): unknown }>()
</script>

<template>
  <div class="bg-muted/50 rounded-lg border p-3">
    <p class="text-muted-foreground text-xs font-medium">{{ label }}</p>
    <p class="mt-1 flex items-start gap-2">
      <component
        :is="client.loopback ? Laptop : Globe"
        class="text-muted-foreground mt-0.5 size-4 shrink-0"
        aria-hidden="true"
      />
      <span class="min-w-0 font-mono text-sm font-semibold break-all" data-test="redirect-host">
        {{ client.redirect_host }}
      </span>
    </p>
    <p class="text-muted-foreground mt-1 text-xs">
      <slot :loopback="client.loopback" />
    </p>
  </div>
</template>
