<script setup lang="ts">
import { toRef } from 'vue'
import { RouterLink } from 'vue-router'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import BinderBook from '@/components/binder/BinderBook.vue'
import BinderShareMenu from '@/components/binder/BinderShareMenu.vue'
import BinderToolbar from '@/components/binder/BinderToolbar.vue'
import CardGridSkeleton from '@/components/cards/CardGridSkeleton.vue'
import CollectionSignInPrompt from '@/components/collection/CollectionSignInPrompt.vue'
import { useBinder } from '@/composables/useBinder'
import { useGameName } from '@/composables/useCatalog'
import { useCollectionQuery } from '@/composables/useCollection'
import { usePageMeta } from '@/lib/seo'
import { useAuthStore } from '@/stores/auth'

// The signed-in user's collection as a virtual binder (`/collection/:game/binder`): 9-pocket
// pages in set or colour order, one page or a two-page spread. The engine is `useBinder` over
// the collection's own list hook; this view only frames it. Like every collection route it is
// public in the router and prompts a signed-out visitor to sign in here instead of bouncing to
// /login (the list query stays idle while signed out).
const props = defineProps<{ game: string }>()
const game = toRef(props, 'game')
const gameName = useGameName(game)
const auth = useAuthStore()

const binder = useBinder(game, { useListQuery: useCollectionQuery })
const { sort, pages, label, total, canPrev, canNext, prev, next, isPending, isError, updating } =
  binder

usePageMeta({
  title: () => `Your ${gameName.value} binder`,
  canonicalPath: () => `/collection/${game.value}/binder`,
  noindex: true,
})
</script>

<template>
  <div class="mx-auto max-w-6xl px-4 py-10">
    <PageBreadcrumbs
      :items="[
        { label: 'Collection', to: '/collection' },
        { label: gameName, to: `/collection/${game}` },
        { label: 'Binder' },
      ]"
    />

    <CollectionSignInPrompt
      v-if="auth.sessionResolved && !auth.isAuthenticated"
      :game-name="gameName"
    />

    <template v-else-if="auth.isAuthenticated">
      <header class="mb-6">
        <h1 class="text-3xl font-semibold tracking-tight">Your {{ gameName }} binder</h1>
        <p class="text-muted-foreground mt-1 text-sm">
          Every card you own, nine to a page — one pocket per printing.
        </p>
      </header>

      <BinderToolbar v-model:sort="sort">
        <BinderShareMenu :game="game" :sort="sort" />
      </BinderToolbar>

      <CardGridSkeleton v-if="isPending" />
      <p v-else-if="isError" class="text-destructive py-12">
        Couldn't load your binder. Please retry.
      </p>
      <div v-else-if="total === 0" class="py-16 text-center">
        <p class="text-muted-foreground">Your {{ gameName }} collection is empty.</p>
        <RouterLink
          :to="`/collection/${game}`"
          class="text-primary mt-4 inline-block underline underline-offset-2"
        >
          Add some cards
        </RouterLink>
      </div>
      <BinderBook
        v-else
        :game="game"
        :pages="pages"
        :label="label"
        :can-prev="canPrev"
        :can-next="canNext"
        :updating="updating"
        @prev="prev"
        @next="next"
      />
    </template>

    <CardGridSkeleton v-else />
  </div>
</template>
