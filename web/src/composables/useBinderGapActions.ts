import { computed, ref, watch, type Ref } from 'vue'
import type { BuyListSource } from '@/components/wishlist/BuyListDialog.vue'
import { useAddBinderGapsToWishlistMutation } from '@/composables/binderQueries'
import {
  ApiError,
  getBinderGapsBuyList,
  type BinderDetail,
  type BinderGapsToWishlistResponse,
} from '@/lib/api'
import type { ScanDestinationKey } from '@/lib/scanDestination'

// The owner's binder page, getting what its reserved gaps still need: "Buy gaps" (the shared
// `BuyListDialog` with this binder's `…/reservations/buy-list` as its source — fetched by the
// dialog only once it opens, as that read is Analytics class), "Add gaps to wish list" (a
// confirmation first, then one `POST …/reservations/wishlist`, whose success runs the wish
// list's own invalidation in the mutation) and the scan page aimed at this binder. Both lists
// are the server's "gaps to buy": every gap — minus, in a linked binder, the ones the
// collection can fill now (`summary.fillable_count`, which "Fill N gaps" places instead), so the
// wording says what is left off. A public read carries no gap count (`reserved_count` null), so
// `hasGaps` is false there and nothing renders.

const plural = (n: number, word: string) => `${n.toLocaleString()} ${word}${n === 1 ? '' : 's'}`

/** One line saying what an "add gaps to wish list" did, from the server's own counts. */
export function gapsWishlistMessage(res: BinderGapsToWishlistResponse): string {
  const skipped =
    res.skipped_fillable > 0
      ? ` ${plural(res.skipped_fillable, 'gap')} your collection can fill ${
          res.skipped_fillable === 1 ? 'was' : 'were'
        } left off.`
      : ''
  if (res.added > 0) {
    const already =
      res.already_wanted > 0
        ? ` · ${res.already_wanted.toLocaleString()} ${
            res.already_wanted === 1 ? 'was' : 'were'
          } already on it`
        : ''
    return `Added ${plural(res.added, 'card')} to your wish list${already}.${skipped}`
  }
  if (res.already_wanted > 0) return `Your wish list already covers these gaps.${skipped}`
  if (res.skipped_fillable > 0) {
    return 'Nothing to add — your collection can fill every gap. “Fill gaps” places them.'
  }
  return 'Nothing to add — no gap here waits for a card that can be bought.'
}

export function useBinderGapActions(
  game: Ref<string>,
  binderId: Ref<number>,
  binder: Ref<BinderDetail | undefined>,
) {
  const reserved = computed(() => binder.value?.summary.reserved_count ?? 0)
  /** The binder has reserved gaps the owner can see (never on a public read). */
  const hasGaps = computed(() => reserved.value > 0)
  /** Gaps the collection can fill now — left off both lists (0 for a standalone binder). */
  const fillable = computed(() =>
    binder.value?.linked ? (binder.value.summary.fillable_count ?? 0) : 0,
  )

  const buySource = computed<BuyListSource>(() => ({
    key: ['binder-gaps-buy-list', game.value, binderId.value],
    load: (token: string) => getBinderGapsBuyList(token, game.value, binderId.value),
  }))
  /** The buy dialog's note: what it leaves off, when a linked binder's collection can fill
   * some gaps. */
  const buyNote = computed(() =>
    fillable.value > 0
      ? `Only the gaps your collection can’t fill. The ${plural(fillable.value, 'gap')} it can ` +
        `${fillable.value === 1 ? 'is' : 'are'} left off — “Fill ${plural(
          fillable.value,
          'gap',
        )}” places ${fillable.value === 1 ? 'it' : 'them'}.`
      : null,
  )
  const buyEmpty = computed(() =>
    fillable.value > 0
      ? 'Nothing to buy — your collection can fill every gap here.'
      : 'Nothing to buy — no gap here waits for a card that can be bought.',
  )

  /** The scan page aimed at this binder: placing whatever is scanned, or only filling its
   * reserved gaps. */
  const scanInto = computed<ScanDestinationKey>(() => ({
    kind: 'binder',
    binderId: binderId.value,
    gapsOnly: false,
  }))
  const scanGaps = computed<ScanDestinationKey>(() => ({
    kind: 'binder',
    binderId: binderId.value,
    gapsOnly: true,
  }))

  const adding = useAddBinderGapsToWishlistMutation()
  /** The "Add gaps to wish list" confirmation; it stays open to show the result. */
  const wishlistOpen = ref(false)
  const result = ref<string | null>(null)
  const error = ref('')
  // A fresh opening asks afresh: the previous answer no longer applies.
  watch(wishlistOpen, (isOpen) => {
    if (isOpen) result.value = null
  })

  /** Add the gaps to buy to the wish list (after the user's yes in the confirmation). */
  async function addToWishlist() {
    if (!binder.value || adding.isPending.value) return
    error.value = ''
    result.value = null
    try {
      const res = await adding.mutateAsync({ game: game.value, binderId: binderId.value })
      result.value = gapsWishlistMessage(res)
    } catch (e) {
      wishlistOpen.value = false
      error.value = e instanceof ApiError ? e.message : 'Could not add the gaps to your wish list.'
    }
  }

  return {
    hasGaps,
    reserved,
    fillable,
    buySource,
    buyNote,
    buyEmpty,
    scanInto,
    scanGaps,
    wishlistOpen,
    addToWishlist,
    result,
    error,
    pending: adding.isPending,
  }
}
