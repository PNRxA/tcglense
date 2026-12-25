import { computed, toValue, type MaybeRefOrGetter } from 'vue'
import type { DeckLegality } from '@/lib/api'

/** Which printings of a deck are about to leave Standard, off the same legality answer the
 * page's banner reads, for the chip on each tile and list row. */
export function useLeavingCards(legality: MaybeRefOrGetter<DeckLegality | null>) {
  const ids = computed(() => new Set(toValue(legality)?.rotation?.card_ids))
  return { leavesStandard: (cardId: string) => ids.value.has(cardId) }
}
