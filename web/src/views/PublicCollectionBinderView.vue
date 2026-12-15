<script setup lang="ts">
import { computed, toRef } from 'vue'
import { RouterLink } from 'vue-router'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import BinderBook from '@/components/binder/BinderBook.vue'
import BinderToolbar from '@/components/binder/BinderToolbar.vue'
import CardGridSkeleton from '@/components/cards/CardGridSkeleton.vue'
import CopyLinkButton from '@/components/shared/CopyLinkButton.vue'
import { useBinder } from '@/composables/useBinder'
import { useGameName } from '@/composables/useCatalog'
import { usePublicCollectionQuery } from '@/composables/usePublicCollection'
import { binderSharePath } from '@/lib/binder'
import { usePageMeta } from '@/lib/seo'

// A user's public collection as a virtual binder (`/u/:handle/:game/binder`) — the shared
// link the owner's binder Share menu copies. Read-only, the same `useBinder` engine fed the
// token-less public list (the handle bound in a closure, the browse view's pattern). It exists
// exactly while that game's collection is public: a private collection and an unknown handle
// are the same 404, rendered as the public views' one "not found" state.
const props = defineProps<{ handle: string; game: string }>()
const handle = toRef(props, 'handle')
const game = toRef(props, 'game')
const gameName = useGameName(game)
// The owner's display handle is the username part of the URL handle (`alice-0001` → `alice`).
const username = computed(() => props.handle.replace(/-\d{1,4}$/, ''))

const binder = useBinder(game, {
  useListQuery: (g, p, q, s, setCode, opts) =>
    usePublicCollectionQuery(handle, g, p, q, s, setCode, opts),
})
const {
  sort,
  pages,
  label,
  total,
  canPrev,
  canNext,
  prev,
  next,
  isPending,
  isError,
  notFound,
  updating,
  viewStartPage,
} = binder

// The link a visitor copies opens on the page and order they're looking at.
const shareUrl = computed(
  () =>
    `${window.location.origin}/u/${handle.value}/${game.value}` +
    binderSharePath(sort.value, viewStartPage.value),
)

usePageMeta({
  title: () => `${username.value}'s ${gameName.value} binder`,
  description: () => `${username.value}'s ${gameName.value} collection as a binder on TCGLense.`,
  canonicalPath: () => `/u/${handle.value}/${game.value}/binder`,
})
</script>

<template>
  <div class="mx-auto max-w-6xl px-4 py-10">
    <div v-if="notFound" class="py-20 text-center">
      <h1 class="text-2xl font-semibold tracking-tight">Collection not found</h1>
      <p class="text-muted-foreground mt-2">This collection is private or doesn't exist.</p>
      <RouterLink to="/" class="text-primary mt-4 inline-block underline underline-offset-2">
        Go home
      </RouterLink>
    </div>

    <template v-else>
      <PageBreadcrumbs
        :items="[
          { label: `@${username}`, to: `/u/${handle}` },
          { label: gameName, to: `/u/${handle}/${game}` },
          { label: 'Binder' },
        ]"
      />

      <header class="mb-6">
        <h1 class="text-3xl font-semibold tracking-tight">
          {{ username }}'s {{ gameName }} binder
        </h1>
      </header>

      <BinderToolbar v-model:sort="sort">
        <CopyLinkButton :url="shareUrl" />
      </BinderToolbar>

      <CardGridSkeleton v-if="isPending" />
      <p v-else-if="isError" class="text-destructive py-12">
        Couldn't load this binder. Please retry.
      </p>
      <p v-else-if="total === 0" class="text-muted-foreground py-16 text-center">
        {{ username }}'s {{ gameName }} collection is empty.
      </p>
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
  </div>
</template>
