<script setup lang="ts">
// A browse page's title row: the title with its quiet facts beside it (default slot), and the
// page's own compact controls or figures at the end (`aside`). One line where it fits.
defineProps<{ title: string }>()
</script>

<template>
  <header class="mb-3 flex flex-wrap items-center justify-between gap-x-6 gap-y-2">
    <div class="flex min-w-0 flex-wrap items-baseline gap-x-3 gap-y-0.5">
      <h1 class="text-2xl font-semibold tracking-tight sm:text-3xl">{{ title }}</h1>
      <p v-if="$slots.default" class="text-muted-foreground text-sm"><slot /></p>
    </div>
    <div v-if="$slots.aside" class="flex flex-wrap items-center gap-2"><slot name="aside" /></div>
  </header>
</template>
