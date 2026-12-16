import { computed, type Ref } from 'vue'
import { useGameName, useUnknownGame } from '@/composables/useCatalog'
import { usePageMeta } from '@/lib/seo'
import { statsPage, type StatsPage } from '@/lib/statsPages'

/** The shared half of every page under `/stats/{game}/…`: its registry entry (so the heading
 * and head tags read the landing tile's own wording — the canonical drops any query, so a
 * search or a later page collapses onto the bare path), the game's display name, and the head
 * tags themselves — a game the catalog doesn't have is a soft 404 (`noindex`, no canonical),
 * matching the API's real 404 for the same URL. `notFound` is the page's own read answering
 * 404, which says the same thing before (or without) the games registry. */
export function useStatsSubpage(
  game: Ref<string>,
  key: string | (() => StatsPage),
  notFound?: Ref<boolean>,
) {
  // A getter where one view serves several pages (the tag browser's two kinds).
  const page = computed(() => (typeof key === 'string' ? statsPage(key) : key()))
  const gameName = useGameName(game)
  const unknownInRegistry = useUnknownGame(game)
  const unknownGame = computed(() => unknownInRegistry.value || (notFound?.value ?? false))

  usePageMeta({
    title: () => `${page.value.title} · ${gameName.value} statistics`,
    description: () => `${gameName.value}: ${page.value.description}`,
    canonicalPath: () => (unknownGame.value ? null : page.value.to(game.value)),
    noindex: unknownGame,
  })

  return { page, gameName, unknownGame }
}
