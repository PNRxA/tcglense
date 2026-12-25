<script setup lang="ts">
import { computed } from 'vue'
import { ArrowRight, ExternalLink } from '@lucide/vue'
import { RouterLink } from 'vue-router'
import GitHubMark from '@/components/GitHubMark.vue'
import HeroDemo from '@/components/home/HeroDemo.vue'
import HomeFeatures from '@/components/home/HomeFeatures.vue'
import HomeMarketPanel from '@/components/home/HomeMarketPanel.vue'
import HomePanel from '@/components/home/HomePanel.vue'
import HomeReleasesPanel from '@/components/home/HomeReleasesPanel.vue'
import HomeRowsSkeleton from '@/components/home/HomeRowsSkeleton.vue'
import HomeSearchScope from '@/components/home/HomeSearchScope.vue'
import HomeSetsPanel from '@/components/home/HomeSetsPanel.vue'
import UniversalSearchBox from '@/components/search/UniversalSearchBox.vue'
import { Button, buttonVariants } from '@/components/ui/button'
import { Skeleton } from '@/components/ui/skeleton'
import { useGamesQuery } from '@/composables/useCatalog'
import { useAuthStore } from '@/stores/auth'

// The signed-out homepage, laid out like the signed-in one (HomeDashboard): what this is and the
// search, then what the catalog has to show today, then what an account adds. The sidebar and
// the footer list every destination, so nothing here is a menu.
//
// `HomeView` also shows it while the session is still unknown, when a link that only makes sense
// signed out holds its place with a skeleton (`auth.sessionResolved`).
const auth = useAuthStore()
const gamesQuery = useGamesQuery()
const games = computed(() => gamesQuery.data.value?.data ?? [])
const game = computed(() => games.value[0]?.id)
</script>

<template>
  <div class="mx-auto max-w-page px-4 pt-6 pb-10">
    <section aria-labelledby="home-heading">
      <div class="grid gap-x-4 xl:grid-cols-[minmax(0,1.7fr)_minmax(0,1fr)]">
        <div class="xl:py-3">
          <h1
            id="home-heading"
            class="text-3xl font-semibold tracking-tight text-balance sm:text-4xl"
          >
            Your collection, priced every day.
          </h1>
          <p class="text-muted-foreground mt-3 max-w-xl text-pretty">
            A free, open-source tracker for your cards, sealed products and decks. Browse the whole
            catalog and its prices without an account.
          </p>
          <div class="mt-5 flex h-11 items-center gap-2">
            <template v-if="auth.sessionResolved">
              <RouterLink to="/register" :class="buttonVariants({ size: 'lg' })" class="h-11">
                Create a free account
                <ArrowRight aria-hidden="true" />
              </RouterLink>
              <RouterLink
                to="/login"
                :class="buttonVariants({ variant: 'ghost', size: 'lg' })"
                class="h-11"
              >
                Sign in
              </RouterLink>
            </template>
            <template v-else>
              <Skeleton class="h-11 w-53" />
              <Skeleton class="h-11 w-24" />
            </template>
          </div>
        </div>
        <HeroDemo class="hidden xl:flex" aria-hidden="true" />
      </div>

      <UniversalSearchBox
        :games="games"
        class="mt-6 [&_input]:border-primary/40 [&_input]:ring-1 [&_input]:ring-primary/10"
      />
      <HomeSearchScope class="mt-3 hidden sm:flex" />
    </section>

    <div
      v-if="game"
      :key="game"
      class="mt-6 grid gap-4 md:grid-cols-2 xl:grid-cols-[minmax(0,1.7fr)_minmax(0,1fr)]"
    >
      <HomeMarketPanel :game="game" class="md:col-span-2 xl:col-span-1" />
      <HomeReleasesPanel :game="game" />
      <HomeSetsPanel :game="game" class="xl:col-span-2" />
    </div>
    <div v-else-if="gamesQuery.isError.value" role="alert" class="mt-6 py-6 text-sm">
      <p class="text-muted-foreground">Couldn't load prices and releases.</p>
      <Button variant="outline" class="mt-3" @click="gamesQuery.refetch()">Try again</Button>
    </div>
    <!-- The registry's one request, before there is a game to read anything for: the same three
         panels, waiting. -->
    <div
      v-else-if="gamesQuery.isPending.value"
      class="mt-6 grid gap-4 md:grid-cols-2 xl:grid-cols-[minmax(0,1.7fr)_minmax(0,1fr)]"
    >
      <HomePanel title="Biggest price movers" pending class="md:col-span-2 xl:col-span-1">
        <template #loading>
          <HomeRowsSkeleton :rows="8" row-class="h-15" class="gap-x-6 gap-y-2 md:grid-cols-2" />
        </template>
      </HomePanel>
      <HomePanel title="Upcoming releases" pending :rows="4" />
      <HomePanel title="Newest sets" pending class="xl:col-span-2">
        <template #loading>
          <HomeRowsSkeleton :rows="6" row-class="h-13" class="gap-x-4 gap-y-1 xl:grid-cols-3" />
        </template>
      </HomePanel>
    </div>

    <HomeFeatures class="mt-10" />

    <section
      aria-labelledby="home-open-source"
      class="mt-4 flex flex-wrap items-center justify-between gap-x-8 gap-y-4 rounded-xl border p-4 sm:p-5"
    >
      <div class="flex min-w-0 items-center gap-4">
        <GitHubMark class="size-8 shrink-0" />
        <div>
          <h2 id="home-open-source" class="text-base font-semibold">Free and open source</h2>
          <p class="text-muted-foreground text-sm text-pretty">
            The API and this site are on GitHub. Export your collection any time.
          </p>
        </div>
      </div>
      <div class="flex flex-wrap items-center gap-2">
        <a
          href="https://github.com/PNRxA/tcglense"
          target="_blank"
          rel="noopener noreferrer"
          :class="buttonVariants({ variant: 'outline' })"
          class="max-md:h-11"
        >
          View on GitHub
          <ExternalLink aria-hidden="true" />
        </a>
        <RouterLink
          v-if="auth.sessionResolved"
          to="/register"
          :class="buttonVariants()"
          class="max-md:h-11"
        >
          Create a free account
        </RouterLink>
        <Skeleton v-else class="h-9 w-44 max-md:h-11" />
      </div>
    </section>
  </div>
</template>
