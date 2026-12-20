import { afterEach, describe, expect, it, vi } from 'vitest'
import { ref } from 'vue'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import { ApiError, type BinderDetail } from '@/lib/api'
import { makeCard } from '@/test/fixtures'
import BinderCardPicker from '../BinderCardPicker.vue'

// The picker's two modes. Pinned: it opens in "Add card" unless told otherwise; "Leave a gap"
// hides the finish, swaps the linked collection warning for the neutral gap hint, searches
// every card in a linked binder, words each result as a reservation, and a click reserves the
// target slot explicitly — never through the placement. Switching mode drops a parked
// collection-consent step, and the mode is locked while a request is in flight.

const mocks = vi.hoisted(() => ({
  place: vi.fn<(vars: unknown) => Promise<unknown>>(),
  reserve: vi.fn<(vars: unknown) => Promise<unknown>>(),
  source: { value: '' as string },
}))

vi.mock('@/composables/binderQueries', async () => {
  const { ref } = await import('vue')
  // `isPending` follows the call, like vue-query's.
  const mutation = (fn: (vars: unknown) => Promise<unknown>) => {
    const isPending = ref(false)
    const mutateAsync = async (vars: unknown) => {
      isPending.value = true
      try {
        return await fn(vars)
      } finally {
        isPending.value = false
      }
    }
    return { mutateAsync, isPending }
  }
  return {
    usePlaceBinderCardsMutation: () => mutation((v) => mocks.place(v)),
    useReserveBinderSlotsMutation: () => mutation((v) => mocks.reserve(v)),
  }
})

const sol = makeCard('sol', { name: 'Sol Ring', set_code: 'cmd', collector_number: '7' })

vi.mock('@/composables/useBinderCardSearch', async () => {
  const { computed, ref } = await import('vue')
  return {
    useBinderCardSearch: (_game: unknown, source: { value: string }) => {
      mocks.source = source
      return {
        hits: computed(() => [{ card: sol, owned: null }]),
        total: ref(1),
        pending: ref(false),
        failed: ref(false),
        debounced: ref('sol'),
      }
    },
  }
})

function detail(over: Partial<BinderDetail> = {}): BinderDetail {
  return {
    id: 4,
    game: 'mtg',
    name: 'Wants',
    description: null,
    color: '#64748b',
    rows: 3,
    cols: 3,
    cover_slots: 0,
    linked: true,
    is_public: false,
    handle: null,
    summary: {
      card_count: 0,
      value_usd: null,
      unpriced_count: 0,
      missing_count: 0,
      reserved_count: 0,
      reserved_value_usd: null,
      reserved_unpriced_count: 0,
      fillable_count: 0,
    },
    slots: [],
    reserved: [],
    created_at: '2024-01-01T00:00:00Z',
    updated_at: '2024-01-01T00:00:00Z',
    ...over,
  }
}

let wrapper: VueWrapper

async function render(binder = detail()) {
  const open = ref(false)
  wrapper = mount(BinderCardPicker, {
    attachTo: document.body,
    props: {
      game: 'mtg',
      binder,
      open: open.value,
      'onUpdate:open': (v: boolean) => wrapper.setProps({ open: v }),
    },
    global: { stubs: { CardImage: true } },
  })
  return wrapper as VueWrapper & {
    vm: { openAt: (p?: number | null, o?: { mode?: 'add' | 'gap' }) => void }
  }
}

function dialog(): HTMLElement {
  const el = document.body.querySelector('[role="dialog"]')
  if (!el) throw new Error('dialog is not open')
  return el as HTMLElement
}

function modeToggle(label: string): HTMLButtonElement {
  const el = Array.from(
    dialog().querySelectorAll<HTMLButtonElement>('[aria-label="Action"] button'),
  ).find((b) => b.textContent?.includes(label))
  if (!el) throw new Error(`no mode ${label}`)
  return el
}

function button(label: string): HTMLButtonElement {
  const el = dialog().querySelector<HTMLButtonElement>(`[aria-label="${label}"]`)
  if (!el) throw new Error(`no button ${label}`)
  return el
}

afterEach(() => {
  wrapper?.unmount()
  document.body.innerHTML = ''
  mocks.place.mockReset()
  mocks.reserve.mockReset()
})

describe('BinderCardPicker', () => {
  it('opens in "Add card" mode by default', async () => {
    const w = await render()
    w.vm.openAt(2)
    await flushPromises()
    expect(dialog().textContent).toContain('Next card goes in slot 3 (page 1).')
    expect(dialog().querySelector('[aria-label="Finish"]')).not.toBeNull()
    expect(mocks.source.value).toBe('collection')
    expect(button('Add Sol Ring (CMD #7)')).toBeTruthy()
  })

  it('reserves the target slot in "Leave a gap" mode', async () => {
    const w = await render()
    w.vm.openAt(2, { mode: 'gap' })
    await flushPromises()
    const text = dialog().textContent ?? ''
    expect(text).toContain('Next gap goes in slot 3 (page 1).')
    expect(text).toContain("A gap holds the pocket for a card you don't have yet")
    expect(text).not.toContain('This binder is linked to your collection')
    expect(dialog().querySelector('[aria-label="Finish"]')).toBeNull()
    expect(mocks.source.value).toBe('all')

    mocks.reserve.mockResolvedValue({
      positions: [2],
      binder: detail({ reserved: [{ position: 2, card: sol, fill_copy: null }] }),
    })
    button('Reserve a gap for Sol Ring (CMD #7)').click()
    await flushPromises()
    expect(mocks.reserve).toHaveBeenCalledWith({
      game: 'mtg',
      binderId: 4,
      items: [{ card_id: 'sol', position: 2 }],
    })
    expect(mocks.place).not.toHaveBeenCalled()
    expect(dialog().textContent).toContain('Reserved slot 3 for Sol Ring.')
    expect(dialog().textContent).toContain('Next gap goes in slot 4 (page 1).')

    // Reopened plainly, it is back to adding — and a linked binder to its collection.
    w.vm.openAt()
    await flushPromises()
    expect(dialog().textContent).toContain('Next card goes in slot 1 (page 1).')
    expect(mocks.source.value).toBe('collection')
  })

  it('reserves an aimed cover pocket in gap mode, worded as the cover', async () => {
    const w = await render(detail({ cover_slots: 2 }))
    w.vm.openAt(-2)
    await flushPromises()
    expect(dialog().textContent).toContain('Next card goes on the cover, pocket 2.')
    // The toggle keeps the cover pocket aimed at.
    modeToggle('Leave a gap').click()
    await flushPromises()
    expect(dialog().textContent).toContain('Next gap goes on the cover, pocket 2.')

    mocks.reserve.mockResolvedValue({
      positions: [-2],
      binder: detail({ cover_slots: 2, reserved: [{ position: -2, card: sol, fill_copy: null }] }),
    })
    button('Reserve a gap for Sol Ring (CMD #7)').click()
    await flushPromises()
    expect(mocks.reserve).toHaveBeenCalledWith({
      game: 'mtg',
      binderId: 4,
      items: [{ card_id: 'sol', position: -2 }],
    })
    expect(dialog().textContent).toContain('Reserved cover pocket 2 for Sol Ring.')
    expect(dialog().textContent).toContain('Next gap goes on the cover, pocket 1.')

    // "Leave gaps" with no pocket chosen never aims at the cover.
    w.vm.openAt(null, { mode: 'gap' })
    await flushPromises()
    expect(dialog().textContent).toContain('Next gap goes in slot 1 (page 1).')
  })

  it('switches mode from its own toggle, keeping the pocket aimed at', async () => {
    const w = await render()
    w.vm.openAt(5)
    await flushPromises()
    modeToggle('Leave a gap').click()
    await flushPromises()
    expect(dialog().textContent).toContain('Next gap goes in slot 6 (page 1).')
    expect(mocks.source.value).toBe('all')
  })

  it('drops a parked collection consent on switching to gap mode, so a click reserves', async () => {
    const w = await render()
    w.vm.openAt(2)
    await flushPromises()
    mocks.place.mockRejectedValueOnce(new ApiError('not covered', 422, 'not_in_collection'))
    button('Add Sol Ring (CMD #7)').click()
    await flushPromises()
    expect(button('Add Sol Ring (CMD #7)').disabled).toBe(true)

    modeToggle('Leave a gap').click()
    await flushPromises()
    const reserveBtn = button('Reserve a gap for Sol Ring (CMD #7)')
    expect(reserveBtn.disabled).toBe(false)
    mocks.reserve.mockResolvedValue({
      positions: [2],
      binder: detail({ reserved: [{ position: 2, card: sol, fill_copy: null }] }),
    })
    reserveBtn.click()
    await flushPromises()
    expect(mocks.reserve).toHaveBeenCalledWith({
      game: 'mtg',
      binderId: 4,
      items: [{ card_id: 'sol', position: 2 }],
    })

    // Back to adding, the stale consent doesn't resurface.
    modeToggle('Add card').click()
    await flushPromises()
    expect(button('Add Sol Ring (CMD #7)').disabled).toBe(false)
    expect(mocks.place).toHaveBeenCalledTimes(1)
  })

  it("can't switch mode while a request is in flight", async () => {
    const w = await render()
    w.vm.openAt(2, { mode: 'gap' })
    await flushPromises()
    let settle!: (v: unknown) => void
    mocks.reserve.mockReturnValue(new Promise((resolve) => (settle = resolve)))
    button('Reserve a gap for Sol Ring (CMD #7)').click()
    await flushPromises()

    const add = modeToggle('Add card')
    expect(add.disabled).toBe(true)
    add.click()
    await flushPromises()
    expect(dialog().textContent).toContain('Leave gaps in')
    expect(modeToggle('Leave a gap').getAttribute('aria-pressed')).toBe('true')

    settle({
      positions: [2],
      binder: detail({ reserved: [{ position: 2, card: sol, fill_copy: null }] }),
    })
    await flushPromises()
    expect(modeToggle('Add card').disabled).toBe(false)
    modeToggle('Add card').click()
    await flushPromises()
    expect(dialog().textContent).toContain('Add cards to')
  })
})
