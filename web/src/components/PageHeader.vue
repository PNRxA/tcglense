<script setup lang="ts">
import type { Component } from 'vue'

// The top of a tool or account page: the title (with an optional icon and a `badge` beside it),
// one description under it, and the page's own actions on the same row. The actions drop below
// the text only when the row runs out of width.
defineProps<{ title: string; icon?: Component }>()

const slots = defineSlots<{ default?(): unknown; badge?(): unknown; actions?(): unknown }>()
</script>

<template>
  <header class="mb-6 flex flex-wrap items-start justify-between gap-x-6 gap-y-3">
    <div class="min-w-0 flex-1 basis-72">
      <h1 class="flex items-center gap-2 text-2xl font-semibold tracking-tight md:text-3xl">
        <component :is="icon" v-if="icon" class="size-6 shrink-0 md:size-7" aria-hidden="true" />
        {{ title }}
        <slot name="badge" />
      </h1>
      <p v-if="slots.default" class="text-muted-foreground mt-1 max-w-3xl text-sm md:text-base">
        <slot />
      </p>
    </div>
    <div v-if="slots.actions" class="flex flex-wrap items-center gap-2">
      <slot name="actions" />
    </div>
  </header>
</template>
