import { computed, ref, type MaybeRefOrGetter, type Ref } from 'vue'
import { getSharedCards, type SharedCards, type SharedCardsScope } from '@/lib/api'
import { deckRowContention, type DeckRowContention } from '@/lib/sharedCards'
import { useAuthedQuery } from '@/lib/queries'

// Cards shared between decks (issue #762) — the `['deck-shared', game, scope]` family. It
// reads both the decks and the collection, so it is invalidated from both sides: every deck
// write through `invalidateDeck` (useDecks.ts), and every collection write through the
// holdings engine's collection-analytics branch (holdingQueries.ts).

/** The cards the caller holds that two or more decks in `scope` run in more copies between
 * them than are held. `scope` is a ref inside the key, so picking another folder or set of
 * decks refetches. `staleTime` defaults to 0 like the needed list's page read: the deck
 * page's markers pass a longer one, since they ride the same entry on every deck visited. */
export function useSharedCardsQuery(
  game: Ref<string>,
  scope: Ref<SharedCardsScope>,
  opts: { staleTime?: number; enabled?: MaybeRefOrGetter<boolean> } = {},
) {
  const options = {
    queryKey: ['deck-shared', game, scope],
    queryFn: (token: string) => getSharedCards(token, game.value, scope.value),
    enabled: opts.enabled,
    staleTime: opts.staleTime ?? 0,
  }
  return useAuthedQuery<SharedCards>(options)
}

/** How long the deck page trusts its contention markers without a write in between. Writes
 * invalidate it either way; this only spares a whole-account scan (an Analytics-class read)
 * on every hop between decks. */
const MARKER_STALE_MS = 5 * 60_000

/** The owner's deck page's contended-copy markers: the all-decks read, fetched once and
 * shared across deck pages, matched to this deck's rows. `contentionFor(cardId, maybeboard)`
 * is `null` for a row no other deck is fighting over (and for every row until the read lands)
 * — and always for a maybeboard row: the read leaves maybeboards out, so the same printing
 * parked there is not part of the contention its main-deck row is. */
export function useDeckContention(
  game: Ref<string>,
  deckId: Ref<number>,
  enabled?: MaybeRefOrGetter<boolean>,
) {
  const scope = ref<SharedCardsScope>({ kind: 'all' })
  const query = useSharedCardsQuery(game, scope, { staleTime: MARKER_STALE_MS, enabled })
  const rows = computed(() => deckRowContention(query.data.value?.data ?? [], deckId.value))

  function contentionFor(cardId: string, maybeboard = false): DeckRowContention | null {
    if (maybeboard) return null
    return rows.value.get(cardId) ?? null
  }

  return { contentionFor }
}
