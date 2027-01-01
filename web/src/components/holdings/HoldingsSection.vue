<script setup lang="ts">
import { computed } from 'vue'
import { LayoutGrid } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import CardSearchBox from '@/components/cards/CardSearchBox.vue'
import SetGridSkeleton from '@/components/cards/SetGridSkeleton.vue'
import SetGroupGrid from '@/components/cards/SetGroupGrid.vue'
import StickySearchBar from '@/components/cards/StickySearchBar.vue'
import SetsScopeToggle from '@/components/collection/SetsScopeToggle.vue'
import ProductHoldingSection from '@/components/products/ProductHoldingSection.vue'
import { buttonVariants } from '@/components/ui/button'
import type { HoldingsLandingState } from '@/composables/useHoldingsLanding'

// The landings' Holdings section: cards or sealed products, each as the set tiles you click into.
// The cards side lists the held sets by default and the whole catalog under "All sets", with a
// name filter; both choices live in the URL (`useHoldingsLanding`). A public mirror (a `handle`)
// is read-only: held sets only, and the sealed switch only when there is something behind it.
const props = defineProps<{ landing: HoldingsLandingState }>()
const {
  game,
  list,
  handle,
  basePath,
  countNoun,
  heldSets,
  hasProductStats,
  showSealed,
  setShowSealed,
  showAllSets,
  setShowAllSets,
  catalogSets,
  filter,
  trimmedFilter,
  filtering,
  groups,
  relatedCount,
  activePending,
  activeError,
  sections,
  ownership,
} = props.landing

const wishlist = list === 'wishlist'
const showKinds = computed(() => !handle.value || hasProductStats.value)
const sealed = computed(() => showSealed.value && showKinds.value)
const viewAll = computed(() =>
  sealed.value
    ? { to: `${basePath.value}/${game.value}/products`, label: 'View all sealed' }
    : { to: `${basePath.value}/${game.value}/cards`, label: 'View all cards' },
)
</script>

<template>
  <section aria-labelledby="holdings-heading">
    <div class="mb-3 flex flex-wrap items-center gap-x-4 gap-y-2">
      <h2 id="holdings-heading" class="text-xl font-semibold tracking-tight">
        {{ wishlist ? 'Wanted' : 'Holdings' }}
      </h2>
      <SetsScopeToggle
        v-if="showKinds"
        :model-value="sealed"
        label="Holdings to show"
        collected-label="Cards"
        second-label="Sealed products"
        class="max-sm:order-last"
        @update:model-value="setShowSealed"
      />
      <p
        v-if="!sealed && !activePending"
        class="text-muted-foreground text-sm max-sm:order-last max-sm:basis-full"
      >
        {{ groups.length }} {{ groups.length === 1 ? 'set' : 'sets' }}
        <template v-if="relatedCount > 0"> · {{ relatedCount }} related</template>
        <template v-if="filtering"> matching “{{ trimmedFilter }}”</template>
      </p>
      <div class="ml-auto flex items-center gap-2">
        <RouterLink
          v-if="sealed && !handle"
          :to="`/sealed/${game}`"
          :class="buttonVariants({ variant: 'ghost' })"
          class="h-11 max-sm:hidden md:h-9"
        >
          Browse sealed
        </RouterLink>
        <RouterLink
          :to="viewAll.to"
          :class="buttonVariants({ variant: 'outline' })"
          class="h-11 md:h-9"
        >
          <LayoutGrid />
          {{ viewAll.label }}
        </RouterLink>
      </div>
    </div>

    <!-- Its own query says whether there is anything to list: the summary may still be loading, or
         have failed, and neither means "none yet". -->
    <ProductHoldingSection v-if="sealed" :key="handle" :game="game" :list="list" :handle="handle">
      <template #empty>
        <div class="py-12 text-center">
          <p class="text-muted-foreground">
            {{
              wishlist
                ? 'No sealed products on your wish list yet.'
                : 'No sealed products in your collection yet.'
            }}
          </p>
          <RouterLink
            :to="`/sealed/${game}`"
            :class="buttonVariants({ variant: 'outline' })"
            class="mt-4"
          >
            Browse sealed products
          </RouterLink>
        </div>
      </template>
    </ProductHoldingSection>

    <template v-else>
      <!-- One row at every width, so its height is known: the all-sets headings below stick right
           under it (their `top-*` is this bar's height: 44px controls on a phone, 36px from md). -->
      <StickySearchBar class="mb-5 flex items-center gap-2 sm:gap-3">
        <SetsScopeToggle
          v-if="!handle"
          :model-value="showAllSets"
          label="Sets to list"
          :collected-label="wishlist ? 'Wishlisted' : 'Collected'"
          @update:model-value="setShowAllSets"
        />
        <CardSearchBox
          v-model="filter"
          class="min-w-0 flex-1 sm:max-w-sm [&_input]:h-11 md:[&_input]:h-9"
          aria-label="Filter sets by name or code"
          placeholder="Filter sets…"
        />
      </StickySearchBar>

      <SetGridSkeleton v-if="activePending" />
      <p v-else-if="activeError" class="text-destructive py-12">
        Couldn't load sets. Please retry.
      </p>
      <p v-else-if="showAllSets && !catalogSets.length" class="text-muted-foreground py-12">
        No sets available yet.
      </p>
      <div v-else-if="!showAllSets && !heldSets.length" class="py-12 text-center">
        <p class="text-muted-foreground">
          <template v-if="handle">
            {{ wishlist ? 'No cards on this wish list.' : 'No cards in this collection.' }}
          </template>
          <template v-else>
            No sets with {{ wishlist ? 'wishlisted' : 'collected' }} cards yet.
          </template>
        </p>
        <button
          v-if="!handle"
          type="button"
          :class="buttonVariants({ variant: 'default' })"
          class="mt-4"
          @click="setShowAllSets(true)"
        >
          <LayoutGrid />
          Show all sets to start adding
        </button>
      </div>
      <p v-else-if="filtering && !groups.length" class="text-muted-foreground py-12">
        No sets match “{{ trimmedFilter }}”.
      </p>

      <!-- All sets: the catalog game view's featured + year sections. -->
      <div v-else-if="showAllSets" class="space-y-10">
        <section v-for="section in sections" :key="section.key">
          <div
            class="bg-background/85 top-safe-17 sticky z-10 -mx-4 mb-3 flex items-baseline gap-2 border-b px-4 py-2 backdrop-blur md:top-safe-15"
          >
            <h3 class="text-xl font-semibold tracking-tight">{{ section.label }}</h3>
            <span class="text-muted-foreground text-sm">
              {{ section.groups.length }} {{ section.groups.length === 1 ? 'set' : 'sets' }}
            </span>
          </div>
          <SetGroupGrid
            :game="game"
            :groups="section.groups"
            :scroll-mt="28"
            :base-path="basePath"
            :query="trimmedFilter"
            :ownership="ownership"
            :count-noun="countNoun"
          />
        </section>
      </div>

      <!-- Held sets only (the default): a flat newest-first grid, sub-sets nested under their
           parent. -->
      <SetGroupGrid
        v-else
        :game="game"
        :groups="groups"
        :scroll-mt="28"
        :base-path="basePath"
        :query="trimmedFilter"
        :ownership="ownership"
        :count-noun="countNoun"
      />
    </template>
  </section>
</template>
