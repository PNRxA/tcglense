<script setup lang="ts" generic="T extends { key: string; label: string }">
// The sections a catalog set landing lists its tiles in: "Featured", then a release year each.
// On a desktop the heading is a column of its own beside the tiles, so a year with one or two
// sets takes one short row, and the page reads as a timeline; below `xl` it is a bar above them.
// Either way it sticks under the page's `StickySearchBar` (60px tall, hence `top-15`).
defineProps<{
  sections: T[]
  /** How many sets a section stands for. */
  count: (section: T) => number
}>()
defineSlots<{ default: (props: { section: T }) => unknown }>()
</script>

<template>
  <div class="space-y-8 xl:space-y-5">
    <section
      v-for="section in sections"
      :key="section.key"
      class="xl:grid xl:grid-cols-[6.5rem_minmax(0,1fr)] xl:gap-x-4 xl:not-first:border-t xl:not-first:pt-5"
    >
      <div
        class="bg-background/85 top-safe-15 sticky z-10 -mx-4 mb-3 flex items-baseline gap-2 border-b px-4 py-2 backdrop-blur xl:top-safe-20 xl:mx-0 xl:mb-0 xl:block xl:self-start xl:border-b-0 xl:bg-transparent xl:p-0 xl:pt-2 xl:backdrop-blur-none"
      >
        <h2 class="text-xl font-semibold tracking-tight">{{ section.label }}</h2>
        <p class="text-muted-foreground text-sm">
          {{ count(section) }} {{ count(section) === 1 ? 'set' : 'sets' }}
        </p>
      </div>
      <div class="min-w-0"><slot :section="section" /></div>
    </section>
  </div>
</template>
