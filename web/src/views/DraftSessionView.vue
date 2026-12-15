<script setup lang="ts">
import { computed, toRef } from 'vue'
import { RouterLink } from 'vue-router'
import LoadingRow from '@/components/cards/LoadingRow.vue'
import DraftBotsReveal from '@/components/draft/DraftBotsReveal.vue'
import DraftDeckOutline from '@/components/draft/DraftDeckOutline.vue'
import DraftPackGrid from '@/components/draft/DraftPackGrid.vue'
import DraftPicksPanel from '@/components/draft/DraftPicksPanel.vue'
import DraftPlayPanel from '@/components/draft/DraftPlayPanel.vue'
import DraftSaveDeckForm from '@/components/draft/DraftSaveDeckForm.vue'
import DraftTableHeader from '@/components/draft/DraftTableHeader.vue'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import { Button } from '@/components/ui/button'
import { useGameName } from '@/composables/useCatalog'
import { useDraftTable } from '@/composables/useDraftTable'
import { draftPath, draftSessionPath, toolsPath } from '@/lib/tools'
import { usePageMeta } from '@/lib/seo'

// One draft: the pack and your picks while drafting, then your pool, the save, the bots' pools
// and the way to the table once it's over. The engine is `useDraftTable`; this page lays out
// what it hands over.
const props = defineProps<{ game: string; id: string }>()
const game = toRef(props, 'game')
const draftId = computed(() => Number(props.id))
const gameName = useGameName(game)

const table = useDraftTable(game, draftId)
const view = table.view
// A hand-edited id (`abc`, `0`, `1.5`) never reaches the server — the query stays disabled,
// and a disabled query is forever "pending" — so it is the not-found state at once.
const invalidId = computed(() => !Number.isInteger(draftId.value) || draftId.value <= 0)
const notFound = computed(() => invalidId.value || table.session.error.value?.status === 404)

const crumbs = computed(() => [
  { label: 'Tools', to: '/tools' },
  { label: gameName.value, to: toolsPath(game.value) },
  { label: 'Draft', to: draftPath(game.value) },
  { label: view.value?.product_name ?? `Draft ${props.id}` },
])

usePageMeta({
  title: () => `${view.value?.product_name ?? 'Draft'} — draft ${gameName.value} with AI bots`,
  canonicalPath: () => draftSessionPath(game.value, draftId.value),
  noindex: true,
})
</script>

<template>
  <div class="mx-auto max-w-6xl px-4 py-8">
    <PageBreadcrumbs :items="crumbs" />

    <!-- What the last pick did, for a screen reader: the grid re-renders with a new pack. -->
    <p class="sr-only" aria-live="polite">{{ table.announcement.value }}</p>

    <div v-if="notFound" class="bg-card rounded-xl border p-8 text-center">
      <p class="font-medium">No such draft</p>
      <p class="text-muted-foreground mx-auto mt-2 max-w-sm text-sm">
        It may have been deleted, or it belongs to another account.
      </p>
      <Button as-child class="mt-4" variant="outline">
        <RouterLink :to="draftPath(game)">Back to drafts</RouterLink>
      </Button>
    </div>
    <LoadingRow v-else-if="table.session.isPending.value" label="Loading the draft…" />
    <p v-else-if="!view" class="text-destructive py-8">Couldn't load this draft. Please retry.</p>

    <div v-else class="space-y-6">
      <DraftTableHeader :view="view" />

      <p v-if="table.error.value" class="text-destructive text-sm" role="alert">
        {{ table.error.value }}
      </p>

      <div
        v-if="!table.complete.value"
        class="grid gap-6 lg:grid-cols-[minmax(0,1fr)_18rem]"
        data-testid="draft-drafting"
      >
        <DraftPackGrid
          :game="game"
          :pack="table.pack.value"
          :selected="table.selected.value"
          :busy="table.busy.value"
          @select="table.select"
          @pick="table.confirm"
        />
        <aside
          class="lg:sticky lg:top-4 lg:max-h-[calc(100vh-2rem)] lg:self-start lg:overflow-y-auto"
        >
          <DraftPicksPanel :picks="view.picks" />
        </aside>
      </div>

      <template v-else>
        <div class="grid gap-6 lg:grid-cols-[minmax(0,1fr)_20rem]" data-testid="draft-complete">
          <section aria-labelledby="draft-pool-heading" class="min-w-0">
            <h2 id="draft-pool-heading" class="mb-2 text-sm font-medium">
              Your pool
              <span class="text-muted-foreground font-normal">· {{ view.picks.length }} cards</span>
            </h2>
            <DraftDeckOutline :picks="view.picks" :deck="view.deck" />
          </section>
          <aside class="space-y-4">
            <DraftSaveDeckForm
              :game="game"
              :draft-id="view.id"
              :product-name="view.product_name"
              :deck-id="view.deck_id"
            />
            <DraftPlayPanel
              :game="game"
              :draft-id="view.id"
              :product-name="view.product_name"
              :deck-id="view.deck_id"
              :bots="view.bots"
            />
          </aside>
        </div>
        <DraftBotsReveal :bots="view.bots" />
      </template>
    </div>
  </div>
</template>
