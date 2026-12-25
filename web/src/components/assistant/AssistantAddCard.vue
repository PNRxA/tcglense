<script setup lang="ts">
import { useId } from 'vue'
import { ArrowRight, Mic, X } from '@lucide/vue'
import { RouterLink, type RouteLocationRaw } from 'vue-router'
import { Button } from '@/components/ui/button'
import {
  ASSISTANT_ADD_CONFIRMS,
  ASSISTANT_ADD_EXAMPLE,
  ASSISTANT_ADD_HOW,
  ASSISTANT_ADD_TITLE,
} from '@/lib/assistantAdd'

// The quiet card that says an AI assistant can add cards from their set codes and numbers.
// Presentational: callers gate it on `useMcpEnabled()`.
defineProps<{
  /** An assistant is already connected: say what to ask it instead of how to connect one. */
  connected?: boolean
  to: RouteLocationRaw
  linkLabel: string
  dismissible?: boolean
}>()
const emit = defineEmits<{ dismiss: [] }>()
const headingId = useId()
</script>

<template>
  <section :aria-labelledby="headingId" class="rounded-xl border p-4 text-sm">
    <div class="flex items-center gap-2">
      <Mic class="text-info size-4 shrink-0" aria-hidden="true" />
      <h2 :id="headingId" class="font-medium">{{ ASSISTANT_ADD_TITLE }}</h2>
      <Button
        v-if="dismissible"
        variant="ghost"
        size="icon"
        class="-my-2 -mr-2 ml-auto size-11 lg:size-9"
        aria-label="Hide this tip"
        @click="emit('dismiss')"
      >
        <X class="size-4" aria-hidden="true" />
      </Button>
    </div>
    <p class="text-muted-foreground mt-1.5 text-pretty">
      <template v-if="connected">Your AI assistant is connected. </template>
      {{ ASSISTANT_ADD_HOW }} {{ ASSISTANT_ADD_CONFIRMS }}
      <template v-if="!connected">Needs an assistant that can connect over MCP.</template>
    </p>
    <p class="bg-muted/60 mt-3 rounded-lg px-3 py-2">“{{ ASSISTANT_ADD_EXAMPLE }}”</p>
    <RouterLink
      :to="to"
      class="text-primary mt-2 inline-flex min-h-11 items-center gap-1 font-medium underline-offset-4 hover:underline lg:min-h-8"
    >
      {{ linkLabel }}
      <ArrowRight class="size-4" aria-hidden="true" />
    </RouterLink>
  </section>
</template>
