<script setup lang="ts">
// The title row every holdings landing opens with: the page's name, and one row of actions beside
// it (below it where the two don't fit). A public mirror passes no actions.
defineProps<{ title: string }>()
</script>

<template>
  <header class="mb-5 flex flex-wrap items-center justify-between gap-x-6 gap-y-3">
    <h1 class="min-w-0 text-2xl font-semibold tracking-tight md:text-3xl">{{ title }}</h1>
    <!-- The row's height is held from the first paint: the controls wait for the session. -->
    <div
      v-if="$slots.actions"
      class="flex min-h-11 w-full flex-wrap items-center gap-2 md:min-h-9 xl:w-auto"
    >
      <slot name="actions" />
    </div>
  </header>
</template>
