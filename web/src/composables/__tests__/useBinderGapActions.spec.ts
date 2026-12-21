import { beforeEach, describe, expect, it, vi } from 'vitest'
import { computed, nextTick, ref } from 'vue'
import { ApiError, type BinderDetail } from '@/lib/api'
import { gapsWishlistMessage, useBinderGapActions } from '@/composables/useBinderGapActions'

// The binder page's gap actions: the buy dialog's source is this binder's gaps-to-buy read,
// the wish-list add goes out only from the confirmation and says what it did, and the scan
// links aim at this binder.

const mocks = vi.hoisted(() => ({
  add: vi.fn<(vars: unknown) => Promise<unknown>>(),
  getBuyList: vi.fn<(...args: unknown[]) => Promise<unknown>>(),
}))

vi.mock('@/composables/binderQueries', async () => {
  const { ref } = await import('vue')
  return {
    useAddBinderGapsToWishlistMutation: () => ({ mutateAsync: mocks.add, isPending: ref(false) }),
  }
})
vi.mock('@/lib/api/binders', async (importOriginal) => ({
  ...(await importOriginal<object>()),
  getBinderGapsBuyList: mocks.getBuyList,
}))

function detail(summary: Partial<BinderDetail['summary']> = {}, linked = true): BinderDetail {
  return {
    id: 4,
    game: 'mtg',
    name: 'Set',
    description: null,
    color: '#64748b',
    rows: 3,
    cols: 3,
    cover_slots: 0,
    linked,
    is_public: false,
    handle: null,
    summary: {
      card_count: 0,
      value_usd: null,
      unpriced_count: 0,
      missing_count: 0,
      reserved_count: 10,
      reserved_value_usd: null,
      reserved_unpriced_count: 0,
      fillable_count: 3,
      ...summary,
    },
    slots: [],
    reserved: [],
    created_at: '2024-01-01T00:00:00Z',
    updated_at: '2024-01-01T00:00:00Z',
  }
}

function setup(b: BinderDetail | undefined = detail()) {
  const binder = ref(b)
  return useBinderGapActions(
    computed(() => 'mtg'),
    computed(() => 4),
    computed(() => binder.value),
  )
}

beforeEach(() => {
  mocks.add.mockReset()
  mocks.getBuyList.mockReset()
})

describe('useBinderGapActions', () => {
  it('plugs this binder’s gaps-to-buy read into the buy dialog', async () => {
    const actions = setup()
    expect(actions.buySource.value.key).toEqual(['binder-gaps-buy-list', 'mtg', 4])
    await actions.buySource.value.load('tok')
    expect(mocks.getBuyList).toHaveBeenCalledWith('tok', 'mtg', 4)
  })

  it('says what the buy list leaves off in a linked binder, and nothing otherwise', () => {
    const linked = setup()
    expect(linked.fillable.value).toBe(3)
    expect(linked.buyNote.value).toContain('The 3 gaps it can are left off')
    expect(linked.buyNote.value).toContain('“Fill 3 gaps”')
    expect(linked.buyEmpty.value).toBe('Nothing to buy — your collection can fill every gap here.')

    const standalone = setup(detail({ fillable_count: 0 }, false))
    expect(standalone.fillable.value).toBe(0)
    expect(standalone.buyNote.value).toBeNull()
  })

  it('has no gaps on a public read (null counts)', () => {
    const actions = setup(detail({ reserved_count: null, fillable_count: null }))
    expect(actions.hasGaps.value).toBe(false)
    expect(actions.fillable.value).toBe(0)
  })

  it('aims the scan links at this binder', () => {
    const actions = setup()
    expect(actions.scanInto.value).toEqual({ kind: 'binder', binderId: 4, gapsOnly: false })
    expect(actions.scanGaps.value).toEqual({ kind: 'binder', binderId: 4, gapsOnly: true })
  })

  it('adds the gaps only when asked, and shows what it did', async () => {
    const actions = setup()
    actions.wishlistOpen.value = true
    await nextTick()
    expect(mocks.add).not.toHaveBeenCalled()
    mocks.add.mockResolvedValueOnce({
      added: 12,
      cards_added: 9,
      already_wanted: 3,
      skipped_fillable: 0,
    })
    await actions.addToWishlist()
    expect(mocks.add).toHaveBeenCalledWith({ game: 'mtg', binderId: 4 })
    expect(actions.result.value).toBe('Added 12 cards to your wish list · 3 were already on it.')
    expect(actions.wishlistOpen.value).toBe(true)
    // A fresh opening asks afresh.
    actions.wishlistOpen.value = false
    await nextTick()
    actions.wishlistOpen.value = true
    await nextTick()
    expect(actions.result.value).toBeNull()
  })

  it('closes the confirmation and reports a refusal on the page', async () => {
    const actions = setup()
    actions.wishlistOpen.value = true
    mocks.add.mockRejectedValueOnce(new ApiError('Too many requests', 429))
    await actions.addToWishlist()
    expect(actions.wishlistOpen.value).toBe(false)
    expect(actions.error.value).toBe('Too many requests')
    expect(actions.result.value).toBeNull()
  })
})

describe('gapsWishlistMessage', () => {
  it.each([
    [
      { added: 1, cards_added: 1, already_wanted: 0, skipped_fillable: 0 },
      'Added 1 card to your wish list.',
    ],
    [
      { added: 4, cards_added: 2, already_wanted: 1, skipped_fillable: 2 },
      'Added 4 cards to your wish list · 1 was already on it. 2 gaps your collection can fill were left off.',
    ],
    [
      { added: 0, cards_added: 0, already_wanted: 5, skipped_fillable: 0 },
      'Your wish list already covers these gaps.',
    ],
    [
      { added: 0, cards_added: 0, already_wanted: 0, skipped_fillable: 3 },
      'Nothing to add — your collection can fill every gap. “Fill gaps” places them.',
    ],
  ])('words %j', (res, text) => {
    expect(gapsWishlistMessage(res)).toBe(text)
  })
})
