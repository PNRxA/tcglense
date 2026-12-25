<script setup lang="ts">
import { computed, ref } from 'vue'
import { RouterLink, useRouter } from 'vue-router'
import { NotebookTabs, Library, Link2, Plus, TriangleAlert } from '@lucide/vue'
import { Button, buttonVariants } from '@/components/ui/button'
import BinderFormDialog, { type BinderFormValues } from '@/components/binders/BinderFormDialog.vue'
import BinderTile from '@/components/binders/BinderTile.vue'
import CountLineCue from '@/components/cards/CountLineCue.vue'
import LoadingRow from '@/components/cards/LoadingRow.vue'
import { useBindersQuery, useCreateBinderMutation } from '@/composables/binderQueries'
import { useGamesQuery } from '@/composables/useCatalog'
import { useStableOrder } from '@/composables/useStableOrder'
import type { ImportBinderRequest } from '@/lib/api'
import { usePageMeta } from '@/lib/seo'
import { useAuthStore } from '@/stores/auth'

// A game's shelf of binders: every binder as a cover (BinderTile), a "New binder" dialog, and
// an empty state that explains the two kinds. A signed-out visitor gets the sign-in prompt in
// place, like the decks landing.
const props = defineProps<{ game: string }>()
const game = computed(() => props.game)
const router = useRouter()
const auth = useAuthStore()

const { data: games } = useGamesQuery()
const gameName = computed(
  () => games.value?.data.find((g) => g.id === props.game)?.name ?? props.game.toUpperCase(),
)
usePageMeta({ title: computed(() => `Your ${gameName.value} binders`), noindex: true })

const bindersQuery = useBindersQuery(game)
// The list comes back newest-edited first; pin this visit's order so a tile can't jump under
// a tap when a refetch lands (the deck shelf's rule).
const binders = useStableOrder(
  () => bindersQuery.data.value?.data ?? [],
  (binder) => binder.id,
)

const createOpen = ref(false)
const create = useCreateBinderMutation()
function openCreate() {
  createOpen.value = true
}
/** The dialog's create: rejects on a refusal (the dialog words it, and runs an import's
 * collection yes on `not_in_collection`); on success opens the new binder. */
async function createBinder(values: BinderFormValues, request?: ImportBinderRequest) {
  const binder = await create.mutateAsync({
    game: props.game,
    body: {
      name: values.name,
      ...(values.description ? { description: values.description } : {}),
      color: values.color,
      rows: values.rows,
      cols: values.cols,
      cover_slots: values.cover_slots,
      linked: values.linked,
      ...(request ? { import: request } : {}),
    },
  })
  createOpen.value = false
  void router.push(`/binders/${props.game}/${binder.id}`)
  return binder
}
</script>

<template>
  <div class="mx-auto max-w-page px-4 pt-6 pb-10">
    <div
      v-if="auth.sessionResolved && !auth.isAuthenticated"
      class="mx-auto max-w-md py-16 text-center"
    >
      <div class="bg-muted mx-auto flex size-12 items-center justify-center rounded-lg">
        <NotebookTabs class="size-6" aria-hidden="true" />
      </div>
      <h1 class="mt-4 text-xl font-semibold">Sign in to use binders</h1>
      <p class="text-muted-foreground mt-2">
        Lay out your {{ gameName }} cards page by page, or build a binder to share. Sign in or
        create a free account to get started.
      </p>
      <div class="mt-6 flex justify-center gap-3">
        <RouterLink
          :class="buttonVariants()"
          :to="{ path: '/login', query: { redirect: `/binders/${game}` } }"
          >Sign in</RouterLink
        >
        <RouterLink
          :class="buttonVariants({ variant: 'outline' })"
          :to="{ path: '/register', query: { redirect: `/binders/${game}` } }"
          >Create account</RouterLink
        >
      </div>
    </div>

    <template v-else>
      <header class="mb-5 flex items-center justify-between gap-3">
        <div class="min-w-0">
          <h1 class="text-2xl font-semibold tracking-tight">{{ gameName }} binders</h1>
          <p class="text-muted-foreground text-sm">
            {{ binders.length }} binder{{ binders.length === 1 ? '' : 's' }}
            <template v-if="bindersQuery.isRefetchError.value">
              ·
              <span class="text-destructive" aria-live="polite">
                <CountLineCue
                  :icon="TriangleAlert"
                  label="Couldn't refresh — showing your last loaded binders."
                />
              </span>
            </template>
          </p>
        </div>
        <Button size="sm" class="shrink-0 max-md:h-11" @click="openCreate"
          ><Plus class="size-4" /> New binder</Button
        >
      </header>

      <LoadingRow v-if="bindersQuery.isPending.value" label="Loading binders…" />
      <p v-else-if="bindersQuery.isLoadingError.value" class="text-destructive py-8">
        Couldn't load your binders. Please retry.
      </p>

      <div v-else-if="binders.length === 0" class="mx-auto max-w-2xl py-10 text-center">
        <div class="bg-muted mx-auto flex size-12 items-center justify-center rounded-lg">
          <NotebookTabs class="size-6" aria-hidden="true" />
        </div>
        <h2 class="mt-4 text-lg font-semibold">No binders yet</h2>
        <p class="text-muted-foreground mt-1 text-sm">A binder can be one of two kinds:</p>
        <div class="mt-5 grid gap-3 text-left sm:grid-cols-2">
          <div class="bg-card rounded-lg border p-4">
            <p class="flex items-center gap-1.5 font-medium">
              <Link2 class="size-4" aria-hidden="true" /> Linked to your collection
            </p>
            <p class="text-muted-foreground mt-1 text-sm">
              Its cards are copies you own — a page-by-page home for your collection. Adding a card
              you don't own yet adds it to your collection too (you'll be asked first).
            </p>
          </div>
          <div class="bg-card rounded-lg border p-4">
            <p class="flex items-center gap-1.5 font-medium">
              <Library class="size-4" aria-hidden="true" /> Standalone
            </p>
            <p class="text-muted-foreground mt-1 text-sm">
              Any cards, never touching your collection — a buy list or a trade binder to share with
              friends.
            </p>
          </div>
        </div>
        <Button class="mt-6" @click="openCreate"><Plus class="size-4" /> New binder</Button>
      </div>

      <div v-else class="grid grid-cols-2 gap-4 sm:grid-cols-3 xl:grid-cols-5 2xl:grid-cols-6">
        <BinderTile
          v-for="binder in binders"
          :key="binder.id"
          :binder="binder"
          :to="`/binders/${game}/${binder.id}`"
        />
      </div>

      <BinderFormDialog
        v-model:open="createOpen"
        mode="create"
        :game="game"
        :create="createBinder"
      />
    </template>
  </div>
</template>
