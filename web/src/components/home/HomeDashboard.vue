<script setup lang="ts">
import { computed } from 'vue'
import { ScanLine } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import HomeOverview from '@/components/home/HomeOverview.vue'
import HomePanel from '@/components/home/HomePanel.vue'
import HomeSearchScope from '@/components/home/HomeSearchScope.vue'
import UniversalSearchBox from '@/components/search/UniversalSearchBox.vue'
import { Button, buttonVariants } from '@/components/ui/button'
import { useGamesQuery } from '@/composables/useCatalog'
import { scanRoute } from '@/lib/scanDestination'

// The signed-in homepage: search and scan at the top, then the user's own library (collection,
// decks, wish list, binders) and what's coming, for the first game in the registry (the search
// box's default too). It also stands in while the session is still being restored — its reads
// simply wait.
//
// No Scan button below md: the tab bar's centre action is one already.
const gamesQuery = useGamesQuery()
const games = computed(() => gamesQuery.data.value?.data ?? [])
const game = computed(() => games.value[0]?.id)
</script>

<template>
  <div class="mx-auto max-w-page px-4 pt-6 pb-10">
    <section aria-labelledby="home-search-heading">
      <h1 id="home-search-heading" class="text-2xl font-semibold tracking-tight sm:text-3xl">
        Search the whole catalog
      </h1>
      <div class="mt-4 flex gap-2.5">
        <UniversalSearchBox
          :games="games"
          class="min-w-0 flex-1 [&_input]:border-primary/40 [&_input]:ring-1 [&_input]:ring-primary/10"
        />
        <RouterLink
          :to="scanRoute({ kind: 'collection' })"
          :class="buttonVariants({ size: 'lg' })"
          class="h-12 shrink-0 rounded-xl max-md:hidden"
        >
          <ScanLine aria-hidden="true" />
          Scan cards
        </RouterLink>
      </div>
      <HomeSearchScope class="mt-3 hidden sm:flex" />
    </section>

    <HomeOverview v-if="game" :key="game" :game="game" class="mt-6" />
    <div v-else-if="gamesQuery.isError.value" role="alert" class="mt-6 py-6 text-sm">
      <p class="text-muted-foreground">Couldn't load your overview.</p>
      <Button variant="outline" class="mt-3" @click="gamesQuery.refetch()">Try again</Button>
    </div>
    <!-- The registry's one request, before there is a game to read anything for: the overview's
         own frame, so its blocks land where these stand. -->
    <div v-else class="mt-6 grid gap-4 xl:grid-cols-[minmax(0,1.7fr)_minmax(0,1fr)]">
      <HomePanel title="Your collection" pending :rows="7" />
      <HomePanel title="Movers in your collection" pending :rows="5" />
      <HomePanel title="Your decks" pending :rows="3" />
      <HomePanel title="Your wish list" pending :rows="3" />
      <HomePanel title="Your binders" pending :rows="3" class="xl:col-span-2" />
      <div class="grid gap-4 xl:col-span-2 xl:grid-cols-2">
        <HomePanel title="Upcoming releases" pending :rows="3" />
        <HomePanel title="Upcoming Secret Lairs" pending :rows="3" />
      </div>
    </div>
  </div>
</template>
