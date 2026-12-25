<script setup lang="ts">
import { computed } from 'vue'
import { RouterLink } from 'vue-router'
import { UserCircle } from '@lucide/vue'
import BinderOwnershipLine from '@/components/binders/BinderOwnershipLine.vue'
import BinderSpread from '@/components/binders/BinderSpread.vue'
import BinderSummaryLine from '@/components/binders/BinderSummaryLine.vue'
import LoadingRow from '@/components/cards/LoadingRow.vue'
import { usePublicBinderQuery } from '@/composables/binderQueries'
import { useBinderOwnership } from '@/composables/useBinderOwnership'
import { filledPageCount, isCoverPosition } from '@/lib/binderPages'
import { usePageMeta } from '@/lib/seo'
import { useAuthStore } from '@/stores/auth'

// A shared binder, read-only: `/u/:handle/binders/:id`. Anyone can view; nothing collection-
// derived is on the wire (the server nulls the owner's flags, so no "not in collection" badge
// can show) and the payload is the same for every visitor. A signed-in visitor on someone
// else's binder also gets a "you own" overlay — *their own* collection, a separate authed read
// (`useBinderOwnership`), never a field of the public payload. Indexable, like a public deck,
// so a shared link previews.
const props = defineProps<{ handle: string; id: string }>()
const handle = computed(() => props.handle)
const binderId = computed(() => Number(props.id))
const auth = useAuthStore()

const query = usePublicBinderQuery(handle, binderId)
const binder = computed(() => query.data.value)
const isOwn = computed(() => !!binder.value && auth.user?.handle === binder.value.handle)

// Signed in with the profile loaded (so `isOwn` can be judged), on someone else's binder.
const ownership = useBinderOwnership(
  computed(() => binder.value?.game ?? ''),
  binder,
  computed(() => auth.isAuthenticated && !!auth.user && !!binder.value && !isOwn.value),
)
// More than one view holds cards (the front cover counts as one), so a page list helps.
const multiPage = computed(() => {
  const b = binder.value
  if (!b) return false
  const positions = b.slots.map((s) => s.position)
  const pages = positions.some((p) => !isCoverPosition(p))
    ? filledPageCount(positions, b.rows, b.cols)
    : 0
  return pages + (positions.some(isCoverPosition) ? 1 : 0) > 1
})

usePageMeta({
  title: () => (binder.value ? `${binder.value.name} · ${props.handle}` : 'Binder'),
  description: () =>
    binder.value
      ? `${binder.value.name} — a ${binder.value.summary.card_count}-card binder shared by ${props.handle} on TCGLense.`
      : '',
  canonicalPath: () => `/u/${props.handle}/binders/${props.id}`,
})
</script>

<template>
  <div class="mx-auto max-w-page px-4 pt-6 pb-10">
    <LoadingRow v-if="query.isPending.value" label="Loading binder…" />
    <div v-else-if="query.isError.value" class="py-20 text-center">
      <h1 class="text-2xl font-semibold tracking-tight">Binder not found</h1>
      <p class="text-muted-foreground mt-2">It doesn't exist or isn't shared.</p>
      <RouterLink :to="`/u/${handle}`" class="text-primary mt-4 inline-block underline">
        View {{ handle }}'s profile
      </RouterLink>
    </div>

    <template v-else-if="binder">
      <header class="mb-6 space-y-2">
        <RouterLink
          :to="`/u/${handle}`"
          class="text-muted-foreground hover:text-foreground inline-flex items-center gap-1.5 text-sm"
        >
          <UserCircle class="size-4" /> {{ handle }}
        </RouterLink>
        <h1 class="text-2xl font-semibold tracking-tight break-words">{{ binder.name }}</h1>
        <p
          v-if="binder.description"
          class="text-muted-foreground max-w-prose text-sm whitespace-pre-line"
        >
          {{ binder.description }}
        </p>
        <BinderSummaryLine :binder="binder" readonly />
        <BinderOwnershipLine
          v-if="ownership.ready.value"
          :summary="ownership.summary.value"
          :multi-page="multiPage"
          :cover-slots="binder.cover_slots"
        />
        <p v-if="isOwn" class="text-sm">
          This is your binder —
          <RouterLink :to="`/binders/${binder.game}/${binder.id}`" class="text-primary underline"
            >edit it</RouterLink
          >.
        </p>
      </header>
      <BinderSpread :game="binder.game" :binder="binder" readonly :owned="ownership.bySlot.value" />
    </template>
  </div>
</template>
