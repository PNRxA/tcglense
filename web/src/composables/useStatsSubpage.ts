import type { Ref } from 'vue'
import { useGameName, useUnknownGame } from '@/composables/useCatalog'
import { usePageMeta } from '@/lib/seo'
import { statsPage } from '@/lib/statsPages'

/** The shared half of every page under `/stats/{game}/…`: its registry entry (so the heading
 * and head tags read the landing tile's own wording), the game's display name, and the head
 * tags themselves — a game the catalog doesn't have is a soft 404 (`noindex`, no canonical),
 * matching the API's real 404 for the same URL. */
export function useStatsSubpage(game: Ref<string>, key: string) {
  const page = statsPage(key)
  const gameName = useGameName(game)
  const unknownGame = useUnknownGame(game)

  usePageMeta({
    title: () => `${page.title} · ${gameName.value} statistics`,
    description: () => `${gameName.value}: ${page.description}`,
    canonicalPath: () => (unknownGame.value ? null : page.to(game.value)),
    noindex: unknownGame,
  })

  return { page, gameName, unknownGame }
}
