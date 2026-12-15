<script setup lang="ts">
import { computed, ref, toRef, watch } from 'vue'
import { Bot, PackageOpen, Swords, Users } from '@lucide/vue'
import { useRoute, useRouter } from 'vue-router'
import LoadingRow from '@/components/cards/LoadingRow.vue'
import StaleNotice from '@/components/cards/StaleNotice.vue'
import DraftProductPicker from '@/components/draft/DraftProductPicker.vue'
import DraftSessionRow from '@/components/draft/DraftSessionRow.vue'
import DraftSetupForm from '@/components/draft/DraftSetupForm.vue'
import PageBreadcrumbs from '@/components/PageBreadcrumbs.vue'
import ToolStageChip from '@/components/tools/ToolStageChip.vue'
import { useGameName } from '@/composables/useCatalog'
import { useDeleteDraft, useDraftSessionsQuery, useStartDraft } from '@/composables/useDraft'
import { useProductEvQuery, useProductQuery } from '@/composables/useProducts'
import { ApiError, type Product } from '@/lib/api'
import { packsPerCopy } from '@/lib/draft'
import { draftPath, draftSessionPath, toolsFor, toolsPath } from '@/lib/tools'
import { usePageMeta } from '@/lib/seo'

// The draft table's landing: choose a product, set the table, deal — and below, the drafts
// already started. `?draft_product=<id>` (the pack opener's "Draft this" link — never `?product=`,
// which is the global product modal's key) preselects a product,
// fetched by id so it need not be on the first page of the list.
const props = defineProps<{ game: string }>()
const game = toRef(props, 'game')

const route = useRoute()
const router = useRouter()
const gameName = useGameName(game)

const product = ref<Product | null>(null)

const preselectId = computed(() => {
  const raw = route.query.draft_product
  return (Array.isArray(raw) ? raw[0] : raw) ?? ''
})
const preselect = useProductQuery(game, preselectId, () => preselectId.value !== '')
// Adopt the linked product once it lands (and again if the link changes); a later choice on
// the page replaces it like any other.
watch(
  () => preselect.data.value,
  (linked) => {
    if (linked && !preselect.isPlaceholderData.value && product.value?.id !== linked.id) {
      product.value = linked
    }
  },
  { immediate: true },
)
const preselectError = computed(() =>
  preselectId.value && preselect.isError.value
    ? "Couldn't find that product — choose one below."
    : null,
)

// The chosen product's booster data (the product page's own EV read, cached alike): how many
// packs one copy opens, so the setup form can apply the server's whole-copies rule.
const productId = computed(() => product.value?.id ?? '')
const ev = useProductEvQuery(game, productId, () => productId.value !== '')
const perCopy = computed(() => (productId.value ? packsPerCopy(ev.data.value?.data?.packs) : null))

const sessions = useDraftSessionsQuery(game)
const drafts = computed(() => sessions.data.value?.data ?? [])

const start = useStartDraft()
const remove = useDeleteDraft()

const startError = computed(() => {
  const error = start.error.value
  if (!error) return null
  return error instanceof ApiError ? error.message : "Couldn't deal the draft. Please retry."
})

async function begin(players: number, packs: number) {
  if (!product.value) return
  const view = await start
    .mutateAsync({
      game: game.value,
      body: { product_id: product.value.id, players, packs_per_player: packs },
    })
    .catch(() => null)
  if (view) await router.push(draftSessionPath(game.value, view.id))
}

function deleteDraft(id: number) {
  return remove.mutateAsync({ game: game.value, id }).catch(() => undefined)
}

const stage = computed(() => toolsFor(game.value).find((tool) => tool.slug === 'draft')?.stage)

const crumbs = computed(() => [
  { label: 'Home', to: '/' },
  { label: 'Tools', to: '/tools' },
  { label: gameName.value, to: toolsPath(game.value) },
  { label: 'Draft' },
])

usePageMeta({
  title: () => `Draft ${gameName.value} with AI bots`,
  description: () =>
    `Open booster packs around a table of AI drafters, pick a pool, and play the deck you ` +
    `drafted.`,
  canonicalPath: () => draftPath(game.value),
  noindex: true,
})
</script>

<template>
  <div class="mx-auto max-w-5xl px-4 py-8">
    <PageBreadcrumbs :items="crumbs" />

    <header class="mb-8">
      <h1 class="flex items-center gap-2 text-3xl font-semibold tracking-tight">
        <PackageOpen class="size-7" aria-hidden="true" />
        Draft with AI bots
        <ToolStageChip v-if="stage" :stage="stage" class="ml-1 self-center text-xs" />
      </h1>
      <p class="text-muted-foreground mt-2 max-w-2xl">
        Sit down at a table of bots, open packs dealt by the pack opener, and pass them round — then
        save what you drafted as a deck and play it.
      </p>
      <ul class="text-muted-foreground mt-4 grid gap-3 text-sm sm:grid-cols-3">
        <li class="flex items-start gap-2">
          <Users class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
          Two to eight seats; the bots pick by rarity, curve and colour.
        </li>
        <li class="flex items-start gap-2">
          <PackageOpen class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
          Packs come from the same seeded opener as the product page.
        </li>
        <li class="flex items-start gap-2">
          <Swords class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
          <span>
            Play your deck at the online table —
            <Bot class="inline size-3.5" aria-hidden="true" /> your AI assistant can bring a bot's.
          </span>
        </li>
      </ul>
    </header>

    <div class="grid gap-6 lg:grid-cols-[minmax(0,1fr)_18rem]">
      <div class="min-w-0 space-y-2">
        <p v-if="preselectError" class="text-warning text-sm">{{ preselectError }}</p>
        <DraftProductPicker v-model="product" :game="game" />
      </div>
      <aside class="lg:sticky lg:top-4 lg:self-start">
        <DraftSetupForm
          :product="product"
          :packs-per-copy="perCopy"
          :busy="start.isPending.value"
          :error="startError"
          @start="begin"
        />
      </aside>
    </div>

    <section class="mt-10">
      <h2 class="mb-3 text-sm font-medium">Your drafts</h2>
      <StaleNotice
        v-if="sessions.isRefetchError.value"
        label="Couldn't refresh — showing your last loaded drafts."
      />
      <LoadingRow v-if="sessions.isPending.value" label="Loading your drafts…" />
      <p v-else-if="sessions.isLoadingError.value" class="text-destructive py-8">
        Couldn't load your drafts. Please retry.
      </p>
      <div v-else-if="drafts.length" class="space-y-2">
        <DraftSessionRow
          v-for="draft in drafts"
          :key="draft.id"
          :game="game"
          :draft="draft"
          :deleting="remove.isPending.value"
          @delete="deleteDraft"
        />
      </div>
      <p v-else class="text-muted-foreground bg-card rounded-xl border p-8 text-center text-sm">
        No drafts yet. Choose a product above and start one.
      </p>
      <p v-if="remove.error.value" class="text-destructive mt-3 text-sm">
        {{ remove.error.value.message }}
      </p>
    </section>
  </div>
</template>
