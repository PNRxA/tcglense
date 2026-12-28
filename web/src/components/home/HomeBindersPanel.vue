<script setup lang="ts">
import { computed, toRef } from 'vue'
import { NotebookTabs, Plus } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import BinderTile from '@/components/binders/BinderTile.vue'
import HomePanel from '@/components/home/HomePanel.vue'
import { buttonVariants } from '@/components/ui/button'
import { Skeleton } from '@/components/ui/skeleton'
import { useBindersQuery } from '@/composables/binderQueries'

// The binders last worked on: one row of the shelf, which the API answers newest edit first.
const props = defineProps<{
  game: string
  /** The block spans both of Home's columns, so its row has room for more covers. */
  wide?: boolean
}>()
const game = toRef(props, 'game')
const query = useBindersQuery(game)
const binders = computed(() => query.data.value?.data ?? [])

// A cover's height follows its width, so the row gains covers as it widens rather than
// stretching them. One class per cover: where in that growth it appears.
const FEWEST_SHOWN = 2
const covers = computed(() =>
  props.wide
    ? ['', '', 'max-sm:hidden', 'max-lg:hidden', 'max-xl:hidden', 'max-2xl:hidden']
    : ['', '', 'max-sm:hidden', 'max-lg:hidden xl:max-2xl:hidden'],
)
const row = computed(() => [
  'grid grid-cols-2 gap-4 sm:grid-cols-3 lg:grid-cols-4',
  props.wide ? 'xl:grid-cols-5 2xl:grid-cols-6' : 'xl:grid-cols-3 2xl:grid-cols-4',
])
</script>

<template>
  <HomePanel
    title="Your binders"
    :to="`/binders/${game}`"
    :link-label="binders.length > FEWEST_SHOWN ? `All ${binders.length} binders` : 'All binders'"
    :pending="query.isPending.value"
    :error="query.isError.value && !query.data.value ? 'Couldn\'t load your binders.' : null"
    @retry="query.refetch()"
  >
    <template #loading>
      <div :class="row" aria-hidden="true">
        <Skeleton
          v-for="(visibility, i) in covers"
          :key="i"
          class="aspect-[4/5] w-full"
          :class="visibility"
        />
      </div>
    </template>

    <ul v-if="binders.length" :class="row">
      <li
        v-for="(binder, i) in binders.slice(0, covers.length)"
        :key="binder.id"
        class="min-w-0"
        :class="covers[i]"
      >
        <BinderTile :binder="binder" :to="`/binders/${game}/${binder.id}`" />
      </li>
    </ul>
    <div v-else class="flex flex-1 flex-col items-start justify-center gap-4 py-4">
      <p class="text-muted-foreground flex items-center gap-2 text-sm">
        <NotebookTabs class="size-4 shrink-0" aria-hidden="true" />
        No binders yet. Lay your cards out page by page, or build one to share.
      </p>
      <RouterLink
        :to="`/binders/${game}`"
        :class="buttonVariants({ variant: 'outline' })"
        class="max-md:h-11"
      >
        <Plus aria-hidden="true" />
        New binder
      </RouterLink>
    </div>
  </HomePanel>
</template>
