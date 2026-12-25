<script setup lang="ts">
import CollectionValueDemo from '@/components/home/CollectionValueDemo.vue'
import DeckOverviewDemo from '@/components/home/DeckOverviewDemo.vue'
import HomeFeatureTile from '@/components/home/HomeFeatureTile.vue'
import LifeCounterDemo from '@/components/home/LifeCounterDemo.vue'
import McpAssistantDemo from '@/components/home/McpAssistantDemo.vue'
import PriceAlertDemo from '@/components/home/PriceAlertDemo.vue'
import ScannerFeatureDemo from '@/components/home/ScannerFeatureDemo.vue'
import { useMcpEnabled } from '@/composables/usePublicConfig'
import { ASSISTANT_ADD_HOW, ASSISTANT_ADD_TITLE } from '@/lib/assistantAdd'
import { CONNECTED_APPS_PATH } from '@/lib/oauthConsent'
import { useAuthStore } from '@/stores/auth'

// What an account adds, on the signed-out Home: two full rows of tiles, and a third with the AI
// assistant only on a deployment that serves the remote MCP endpoint (`MCP_ENABLED`). That one
// opens the section and takes its whole row, so the grid is full with or without it.
//
// A tile whose page is useless without an account goes to sign-up and comes back to it; that
// link waits for the session (`pending`).
const auth = useAuthStore()
const mcpEnabled = useMcpEnabled()
const ASSISTANT_BODY = `${ASSISTANT_ADD_HOW} Connect Claude, ChatGPT or another MCP (Model Context Protocol) client. It is told to show you exactly what will change and wait for your yes before every change to your collection, wish list, decks, sharing or price alerts.`
const signUpFor = (redirect: string) => ({ path: '/register', query: { redirect } })
</script>

<template>
  <section aria-labelledby="home-features">
    <h2 id="home-features" class="text-xl font-semibold tracking-tight">With a free account</h2>
    <p class="text-muted-foreground mt-1 text-sm">
      All you need is an email address. The previews below use sample data.
    </p>
    <div class="mt-4 grid gap-4 md:grid-cols-2 xl:grid-cols-12">
      <HomeFeatureTile
        v-if="mcpEnabled"
        class="md:col-span-2 xl:col-span-12"
        wide
        :title="ASSISTANT_ADD_TITLE"
        :body="ASSISTANT_BODY"
        :to="signUpFor(CONNECTED_APPS_PATH)"
        link-label="Sign up to connect"
        :pending="!auth.sessionResolved"
      >
        <template #demo><McpAssistantDemo /></template>
      </HomeFeatureTile>
      <HomeFeatureTile
        class="md:col-span-2 xl:col-span-7"
        title="Your collection's value"
        body="Count regular and foil copies and sealed products, and chart what they're worth. Import from Archidekt, Moxfield, ManaBox or Mythic Tools."
        to="/collection"
        link-label="Start a collection"
      >
        <template #demo><CollectionValueDemo /></template>
      </HomeFeatureTile>
      <HomeFeatureTile
        class="xl:col-span-5"
        title="Card scanner"
        body="Match a card by its artwork, confirm the exact printing, add it. Photos are processed locally and never uploaded."
        :to="signUpFor('/scan')"
        link-label="Sign up to scan"
        :pending="!auth.sessionResolved"
      >
        <template #demo><ScannerFeatureDemo /></template>
      </HomeFeatureTile>
      <HomeFeatureTile
        class="xl:col-span-5"
        title="Decks"
        body="Build or import a deck, then check its legality, bracket, mana base, combos and cheapest printings."
        to="/decks"
        link-label="Start a deck"
      >
        <template #demo><DeckOverviewDemo /></template>
      </HomeFeatureTile>
      <HomeFeatureTile
        class="xl:col-span-4"
        title="Life counter"
        body="Score up to six players. Finished games count toward your decks' records and leagues."
        to="/tools"
        link-label="Open tools"
      >
        <template #demo><LifeCounterDemo /></template>
      </HomeFeatureTile>
      <HomeFeatureTile
        class="xl:col-span-3"
        title="Price alerts"
        body="A message when a card or sealed product crosses your target."
        :to="signUpFor('/alerts')"
        link-label="Set one up"
        :pending="!auth.sessionResolved"
      >
        <template #demo><PriceAlertDemo /></template>
      </HomeFeatureTile>
    </div>
  </section>
</template>
