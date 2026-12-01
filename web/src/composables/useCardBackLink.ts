import type { Ref } from 'vue'
import { usePageBackLink } from '@/composables/usePageBackLink'
import type { Card } from '@/lib/api'

// List routes scoped to a single set (catalog / collection / wish list): when the previous page
// is the card's own set, the set name is the natural back-link label.
const SET_SCOPED_ROUTES = new Set(['set', 'game-collection-set', 'wishlist-set'])

/**
 * The card-detail "back" link (issue #18): the last page the user was on — the catalog, a
 * collection or wish list (all cards, a set, or a search), a sealed product's "Cards in this
 * product", a precon, another card… — rather than always the set. The tracking lives in
 * router/pageReferrer.ts (through usePageBackLink): in-page navigations such as opening and
 * closing the card modal never move it, and the target never carries modal state, so arriving
 * via a list's modal "Open full page" returns to the clean list (its page/search/sort kept), and
 * opening then closing a modal on this page doesn't turn "back" into "re-open the modal".
 * Reactive, so a card→card navigation (another printing) updates it even though this view is
 * reused (issue #63).
 *
 * Labelled with the card's set name when the previous page is that set's list; with no previous
 * page (a direct load, a fresh tab) it falls back to the card's set page.
 */
export function useCardBackLink(game: Ref<string>, card: Ref<Card | undefined>) {
  return usePageBackLink({
    label: (from) =>
      SET_SCOPED_ROUTES.has(from.name as string) &&
      card.value &&
      from.params.code === card.value.set_code
        ? card.value.set_name
        : undefined,
    fallback: () => ({
      to: card.value ? `/cards/${game.value}/sets/${card.value.set_code}` : `/cards/${game.value}`,
      label: card.value?.set_name ?? 'Back',
    }),
  })
}
