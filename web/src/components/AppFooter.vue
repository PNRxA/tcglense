<script setup lang="ts">
import { Heart } from '@lucide/vue'
import { RouterLink, useRouter } from 'vue-router'
import GitHubMark from '@/components/GitHubMark.vue'
import { Button } from '@/components/ui/button'
import { publicNavItems } from '@/lib/nav'
import { prefetchRouteChunks } from '@/lib/prefetch'

// Build-time app version (injected via the `define` in vite.config.ts), shown next to the
// brand so visitors and bug reporters can tell which release is deployed (issue #250).
const version = import.meta.env.VITE_APP_VERSION

// Site-wide footer, mounted once in App.vue so it renders on every route. It carries the
// data-source credits (Scryfall / TCGCSV / MTGJSON / Commander Spellbook), the GitHub links, the Terms/Privacy
// links, and the required WotC Fan Content disclaimer — placed wherever card data/images
// render (nearly every page). Fully static: no queries, no auth reads, identical signed in
// or out.

// The Product column is *derived* from the nav registry (`lib/nav.ts`), not hand-written:
// it used to be the third copy of the app's information architecture and had already
// drifted from both navs. Add a destination there and it appears here too. Deliberately
// the pure `publicNavItems()` and not `useNav()` — the composable reads `useGamesQuery`,
// which would cost this component its "fully static" promise; the footer lists the
// all-games landings only and never expands per game. `publicNavItems()` also decides what
// belongs here: account-gated items (none today) are out, and so are the bare top-bar links —
// which is why the API reference stays below in Project rather than moving up.
const productItems = publicNavItems()

// The legal pages are lazy-loaded route chunks; warm them on hover/focus so the click
// lands on a loaded view (see lib/prefetch.ts — chunks only, never data/images). The
// other footer links are external <a> tags (no chunk) or already-loaded routes.
const router = useRouter()
const warm = (to: string) => prefetchRouteChunks(router, to)
</script>

<template>
  <!-- Below md the shell's own bottom padding (the tab bar's height) holds the inset. -->
  <footer class="md:pb-safe-0 border-t">
    <div class="mx-auto max-w-page px-4 py-10">
      <!-- Tier 1: link columns. Col 1 is the brand; cols 2–4 sit inside one Footer nav
           landmark (display:contents so the grid still lays them out); Product, the long one, runs in two. -->
      <div class="grid gap-8 sm:grid-cols-2 lg:grid-cols-5">
        <div>
          <div class="flex items-baseline gap-2">
            <!-- Same wordmark treatment as the header brand — the footer carries the
              accent too. -->
            <RouterLink to="/" class="font-heading text-lg font-bold tracking-tight"
              >TCG<span class="text-primary">Lense</span></RouterLink
            >
            <span class="text-muted-foreground text-xs font-medium">v{{ version }}</span>
          </div>
          <p class="text-muted-foreground mt-2 text-sm text-pretty">
            Track trading-card prices, your collection, and your decks.
          </p>
          <div class="mt-3 flex items-center gap-3">
            <a
              href="https://github.com/PNRxA/tcglense"
              target="_blank"
              rel="noopener noreferrer"
              aria-label="TCGLense on GitHub"
              class="text-muted-foreground hover:text-foreground inline-flex transition-colors"
            >
              <GitHubMark class="size-5" />
            </a>
            <Button as-child variant="outline" size="sm">
              <a
                href="https://github.com/sponsors/PNRxA"
                target="_blank"
                rel="noopener noreferrer"
                aria-label="Sponsor TCGLense on GitHub"
              >
                <Heart class="size-4 fill-rose-500 text-rose-500" />
                Donate
              </a>
            </Button>
          </div>
        </div>

        <nav aria-label="Footer" class="contents">
          <div class="lg:col-span-2">
            <h2 class="text-muted-foreground text-xs font-medium tracking-wide uppercase">
              Product
            </h2>
            <ul class="mt-3 grid grid-cols-2 gap-x-4 gap-y-2">
              <li v-for="item in productItems" :key="item.id">
                <RouterLink
                  :to="item.landing"
                  class="text-muted-foreground hover:text-foreground text-sm transition-colors"
                >
                  {{ item.label }}
                </RouterLink>
              </li>
            </ul>
          </div>

          <div>
            <h2 class="text-muted-foreground text-xs font-medium tracking-wide uppercase">
              Data sources
            </h2>
            <ul class="mt-3 space-y-2">
              <li>
                <a
                  href="https://scryfall.com"
                  target="_blank"
                  rel="noopener noreferrer"
                  class="text-muted-foreground hover:text-foreground text-sm transition-colors"
                >
                  Scryfall
                </a>
              </li>
              <li>
                <a
                  href="https://tcgcsv.com"
                  target="_blank"
                  rel="noopener noreferrer"
                  class="text-muted-foreground hover:text-foreground text-sm transition-colors"
                >
                  TCGCSV
                </a>
              </li>
              <li>
                <a
                  href="https://mtgjson.com"
                  target="_blank"
                  rel="noopener noreferrer"
                  class="text-muted-foreground hover:text-foreground text-sm transition-colors"
                >
                  MTGJSON
                </a>
              </li>
              <li>
                <a
                  href="https://commanderspellbook.com"
                  target="_blank"
                  rel="noopener noreferrer"
                  class="text-muted-foreground hover:text-foreground text-sm transition-colors"
                >
                  Commander Spellbook
                </a>
              </li>
            </ul>
          </div>

          <div>
            <h2 class="text-muted-foreground text-xs font-medium tracking-wide uppercase">
              Project
            </h2>
            <ul class="mt-3 space-y-2">
              <li>
                <a
                  href="https://github.com/PNRxA/tcglense"
                  target="_blank"
                  rel="noopener noreferrer"
                  class="text-muted-foreground hover:text-foreground text-sm transition-colors"
                >
                  GitHub
                </a>
              </li>
              <li>
                <a
                  href="https://github.com/PNRxA/tcglense/issues"
                  target="_blank"
                  rel="noopener noreferrer"
                  class="text-muted-foreground hover:text-foreground text-sm transition-colors"
                >
                  Report an issue
                </a>
              </li>
              <li>
                <RouterLink
                  to="/docs"
                  class="text-muted-foreground hover:text-foreground text-sm transition-colors"
                  @pointerenter="warm('/docs')"
                  @focusin="warm('/docs')"
                >
                  API
                </RouterLink>
              </li>
              <li>
                <a
                  href="https://github.com/PNRxA/tcglense-cli"
                  target="_blank"
                  rel="noopener noreferrer"
                  class="text-muted-foreground hover:text-foreground text-sm transition-colors"
                >
                  Command-line app
                </a>
              </li>
              <li>
                <RouterLink
                  to="/terms"
                  class="text-muted-foreground hover:text-foreground text-sm transition-colors"
                  @pointerenter="warm('/terms')"
                  @focusin="warm('/terms')"
                >
                  Terms of Service
                </RouterLink>
              </li>
              <li>
                <RouterLink
                  to="/privacy"
                  class="text-muted-foreground hover:text-foreground text-sm transition-colors"
                  @pointerenter="warm('/privacy')"
                  @focusin="warm('/privacy')"
                >
                  Privacy Policy
                </RouterLink>
              </li>
            </ul>
          </div>
        </nav>
      </div>

      <!-- Tier 2: legally-required small print — the WotC Fan Content disclaimer, the
           open-data attribution, and the price-estimate caveat. -->
      <div class="text-muted-foreground mt-8 space-y-2 border-t pt-6 text-xs text-pretty">
        <p>
          TCGLense is unofficial Fan Content permitted under the Fan Content Policy. Not approved or
          endorsed by Wizards. Portions of the materials used are property of Wizards of the Coast.
          © Wizards of the Coast LLC.
        </p>
        <p>
          Card data and images courtesy of Scryfall. Sealed product pricing from TCGCSV; sealed
          product contents, booster sheets, and preconstructed decklists from MTGJSON; combo data
          from Commander Spellbook. None of these projects endorses or is affiliated with TCGLense.
        </p>
        <p>
          Prices are estimates for informational purposes only and can lag the market. They are not
          financial advice.
        </p>
      </div>
    </div>
  </footer>
</template>
