import type { Ref } from 'vue'
import { usePageBackLink } from '@/composables/usePageBackLink'

/**
 * The sealed-product "back" link (issue #203): the last page the user was on — the sealed
 * catalog (landing, flat browse or a set), the collection or wish list, a card's page, a list
 * whose card modal linked here, another sealed product ("What's in the box"), a precon's "Buy
 * sealed"… — rather than always the sealed browse. The tracking lives in router/pageReferrer.ts
 * (through usePageBackLink): in-page navigations (opening/closing a card modal from "Cards in
 * this product", its search/sort, the pack opener) never move it, and the target never carries
 * modal state — arriving from a card modal over a list returns to the clean list (its state
 * kept), not to the list with the modal re-opened. Reactive, so a product→product navigation
 * updates it even though this view is reused.
 *
 * With no previous page (a direct load, a fresh tab) it falls back to the per-game sealed browse.
 */
export function useProductBackLink(game: Ref<string>) {
  return usePageBackLink({
    fallback: () => ({ to: `/sealed/${game.value}`, label: 'Sealed products' }),
  })
}
