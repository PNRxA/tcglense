import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h } from 'vue'
import { flushPromises, mount } from '@vue/test-utils'
import DeckHistory from '@/components/decks/DeckHistory.vue'
import { makeCard } from '@/test/fixtures'
import { ApiError } from '@/lib/api'
import type { DeckSnapshotDiff, DeckSnapshotRestore, DeckSnapshotSummary } from '@/lib/api'

// The History panel (issue #764) around the server's snapshots: it reads nothing until opened,
// lists newest first with the automatic marker, takes a snapshot (and shows the server's cap
// message verbatim), restores only after a confirmation that says what happens, reports the
// result with its undo, words a diff by direction, and says what an empty list is for.

const state = vi.hoisted(() => ({
  snapshots: [] as DeckSnapshotSummary[],
  pending: false,
  loadingError: false,
  enabledRef: null as { value: boolean } | null,
  // When the list last loaded — the wall clock's own reading is the page's "now".
  updatedAt: { value: 0 },
  diff: null as DeckSnapshotDiff | null,
  create: vi.fn<(vars: unknown) => Promise<unknown>>(),
  restore: vi.fn<(vars: unknown) => Promise<unknown>>(),
  remove: vi.fn<(vars: unknown) => Promise<unknown>>(),
}))

vi.mock('@/composables/useDeckSnapshots', async () => {
  const { computed, ref } = await import('vue')
  state.updatedAt = ref(0)
  const mutation = (fn: (vars: unknown) => Promise<unknown>) => {
    const isPending = ref(false)
    return {
      isPending,
      mutateAsync: async (vars: unknown) => {
        isPending.value = true
        try {
          return await fn(vars)
        } finally {
          isPending.value = false
        }
      },
    }
  }
  return {
    useDeckSnapshotsQuery: (_g: unknown, _d: unknown, enabled: { value: boolean }) => {
      state.enabledRef = enabled
      return {
        data: computed(() => (state.pending ? undefined : { data: state.snapshots })),
        dataUpdatedAt: computed(() => state.updatedAt.value),
        isPending: computed(() => state.pending),
        isLoadingError: computed(() => state.loadingError),
        isRefetchError: computed(() => false),
        refetch: () => {},
      }
    },
    useDeckSnapshotDiffQuery: () => ({
      data: computed(() => state.diff ?? undefined),
      isPending: computed(() => state.diff == null),
      isFetching: computed(() => false),
      isLoadingError: computed(() => false),
      isRefetchError: computed(() => false),
    }),
    useCreateDeckSnapshotMutation: () => mutation((v) => state.create(v)),
    useRestoreDeckSnapshotMutation: () => mutation((v) => state.restore(v)),
    useDeleteDeckSnapshotMutation: () => mutation((v) => state.remove(v)),
  }
})

vi.mock('@/composables/useDetailModalLink', () => ({
  useDetailModalLink: () => ({
    hrefFor: (_kind: string, game: string, id: string) => `/cards/${game}/cards/${id}`,
    onActivate: () => {},
    warm: () => {},
  }),
}))

// The sheet and dialog render in place (no portal), and only while open, so what is on
// screen is what the DOM holds.
const OpenGate = defineComponent({
  props: { open: { type: Boolean, default: false } },
  setup(props, { slots }) {
    return () => (props.open ? h('div', slots.default?.()) : null)
  },
})
const Box = defineComponent({
  setup(_, { slots }) {
    return () => h('div', slots.default?.())
  },
})
const stubs = {
  Sheet: OpenGate,
  SheetContent: Box,
  SheetHeader: Box,
  SheetTitle: Box,
  SheetDescription: Box,
  Dialog: OpenGate,
  DialogContent: Box,
  DialogTitle: Box,
  DialogDescription: Box,
  DialogClose: { template: '<button type="button"><slot /></button>' },
}

function snapshot(over: Partial<DeckSnapshotSummary> = {}): DeckSnapshotSummary {
  return {
    id: 1,
    label: 'Before the swap',
    origin: 'manual',
    card_count: 60,
    created_at: '2026-12-10T11:00:00Z',
    ...over,
  }
}

function mountPanel(open = true) {
  return mount(DeckHistory, {
    props: { game: 'mtg', deckId: 7, open },
    global: { stubs },
  })
}

function button(wrapper: ReturnType<typeof mountPanel>, text: string) {
  const found = wrapper.findAll('button').filter((b) => b.text().trim() === text)
  expect(found.length, `button "${text}"`).toBeGreaterThan(0)
  return found[0]!
}

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['Date'] })
  vi.setSystemTime(Date.parse('2026-12-10T12:00:00Z'))
  state.updatedAt.value = Date.parse('2026-12-10T12:00:00Z')
  state.snapshots = []
  state.pending = false
  state.loadingError = false
  state.enabledRef = null
  state.diff = null
  state.create.mockReset().mockResolvedValue(snapshot({ id: 9 }))
  state.restore.mockReset()
  state.remove.mockReset().mockResolvedValue(undefined)
})

afterEach(() => {
  vi.useRealTimers()
})

describe('DeckHistory', () => {
  it('measures relative times from the clock when the sheet opens, not the last load', async () => {
    state.snapshots = [snapshot({ id: 1, created_at: '2026-12-10T11:00:00Z' })]
    const wrapper = mountPanel()
    expect(wrapper.find('[data-test="snapshot-row"]').text()).toContain('1 hour ago')

    // Closed for three hours; the list's cached data still dates from 12:00.
    await wrapper.setProps({ open: false })
    vi.setSystemTime(Date.parse('2026-12-10T15:00:00Z'))
    await wrapper.setProps({ open: true })
    expect(wrapper.find('[data-test="snapshot-row"]').text()).toContain('4 hours ago')

    // A refetch landing re-reads the clock too.
    vi.setSystemTime(Date.parse('2026-12-10T17:00:00Z'))
    state.updatedAt.value = Date.parse('2026-12-10T17:00:00Z')
    await wrapper.vm.$nextTick()
    expect(wrapper.find('[data-test="snapshot-row"]').text()).toContain('6 hours ago')
  })

  it('sends one restore for a fast double click on the confirmation', async () => {
    state.snapshots = [snapshot({ id: 1, label: 'v1' })]
    let resolve!: (value: unknown) => void
    state.restore.mockReturnValue(new Promise((r) => (resolve = r)))
    const wrapper = mountPanel()
    await button(wrapper, 'Restore').trigger('click')
    const restoreButtons = wrapper.findAll('button').filter((b) => b.text().trim() === 'Restore')
    const confirm = restoreButtons[restoreButtons.length - 1]!.element as HTMLButtonElement
    // Two native clicks in one tick: the `:disabled` binding has not re-rendered in between.
    confirm.click()
    confirm.click()
    await flushPromises()
    expect(state.restore).toHaveBeenCalledTimes(1)

    resolve({
      deck: {},
      restored: state.snapshots[0]!,
      undo_snapshot: snapshot({ id: 5, origin: 'auto', label: 'Before restoring “v1”' }),
      restored_cards: 60,
      skipped: [],
    })
    await flushPromises()
    expect(wrapper.find('[data-test="restore-result"]').exists()).toBe(true)
  })

  it('reads nothing until the panel is opened', async () => {
    const wrapper = mountPanel(false)
    expect(state.enabledRef?.value).toBe(false)
    await wrapper.setProps({ open: true })
    expect(state.enabledRef?.value).toBe(true)
  })

  it('says what a snapshot is for when there are none', () => {
    const wrapper = mountPanel()
    expect(wrapper.text()).toContain('No snapshots yet')
    expect(wrapper.text()).toContain('restore it')
  })

  it('lists snapshots with their time, card count and the automatic marker', () => {
    state.snapshots = [
      snapshot({ id: 2, origin: 'auto', label: 'Before restoring “v1”', card_count: 58 }),
      snapshot({ id: 1, label: null, card_count: 1 }),
    ]
    const wrapper = mountPanel()
    const rows = wrapper.findAll('[data-test="snapshot-row"]')
    expect(rows).toHaveLength(2)
    expect(rows[0]!.text()).toContain('Before restoring “v1”')
    expect(rows[0]!.text()).toContain('Automatic')
    expect(rows[0]!.text()).toContain('1 hour ago')
    expect(rows[0]!.text()).toContain('58 cards')
    expect(rows[1]!.text()).toContain('Snapshot of')
    expect(rows[1]!.text()).not.toContain('Automatic')
    expect(rows[1]!.text()).toContain('1 card')
  })

  it("marks a snapshot taken before an assistant's edit as automatic, titled by its kind", () => {
    state.snapshots = [
      snapshot({ id: 3, origin: 'assistant', label: "Before an assistant's edit" }),
      snapshot({ id: 2, origin: 'auto', label: 'Before restoring “v1”' }),
      snapshot({ id: 1 }),
    ]
    const wrapper = mountPanel()
    const chips = wrapper.findAll('[data-test="snapshot-origin"]')
    expect(chips).toHaveLength(2)
    expect(chips[0]!.text()).toBe('Automatic')
    expect(chips[0]!.attributes('title')).toContain("AI assistant's edit")
    expect(chips[0]!.attributes('title')).toContain('undoing every change since')
    expect(chips[1]!.attributes('title')).toContain('before a restore')
  })

  it('takes a snapshot with the trimmed label, or none', async () => {
    const wrapper = mountPanel()
    await wrapper.find('input').setValue('  v2 draft ')
    await wrapper.find('form').trigger('submit')
    await flushPromises()
    expect(state.create).toHaveBeenCalledWith({ game: 'mtg', deckId: 7, label: 'v2 draft' })
    expect((wrapper.find('input').element as HTMLInputElement).value).toBe('')

    await wrapper.find('form').trigger('submit')
    await flushPromises()
    expect(state.create).toHaveBeenLastCalledWith({ game: 'mtg', deckId: 7, label: null })
  })

  it("surfaces the server's cap message and keeps the label", async () => {
    state.create.mockRejectedValue(
      new ApiError('a deck can keep at most 25 snapshots — delete one first', 422),
    )
    const wrapper = mountPanel()
    await wrapper.find('input').setValue('one too many')
    await wrapper.find('form').trigger('submit')
    await flushPromises()
    expect(wrapper.text()).toContain('a deck can keep at most 25 snapshots — delete one first')
    expect((wrapper.find('input').element as HTMLInputElement).value).toBe('one too many')
  })

  it('restores only after a confirmation that says what it does, then offers the undo', async () => {
    state.snapshots = [snapshot({ id: 1, label: 'v1' })]
    const undo = snapshot({ id: 5, origin: 'auto', label: 'Before restoring “v1”' })
    const result: DeckSnapshotRestore = {
      deck: {} as DeckSnapshotRestore['deck'],
      restored: state.snapshots[0]!,
      undo_snapshot: undo,
      restored_cards: 59,
      skipped: [{ name: 'Vanished Card', section: 'Main', quantity: 1, foil_quantity: 0 }],
    }
    state.restore.mockResolvedValue(result)
    const wrapper = mountPanel()

    await button(wrapper, 'Restore').trigger('click')
    expect(state.restore).not.toHaveBeenCalled()
    const text = wrapper.text()
    expect(text).toContain('Restore “v1”?')
    expect(text).toContain("replaces this deck's cards and sections")
    expect(text).toContain('name, format and description are kept')
    expect(text).toContain('saved automatically first')

    // The dialog's own Restore is the last button of that name.
    const restoreButtons = wrapper.findAll('button').filter((b) => b.text().trim() === 'Restore')
    await restoreButtons[restoreButtons.length - 1]!.trigger('click')
    await flushPromises()
    expect(state.restore).toHaveBeenCalledWith({ game: 'mtg', deckId: 7, snapshotId: 1 })

    const notice = wrapper.find('[data-test="restore-result"]')
    expect(notice.text()).toContain('Restored “v1” — 59 cards.')
    expect(notice.text()).toContain('1 card is no longer in the catalog and was skipped.')
    expect(notice.text()).toContain('1× Vanished Card — Main')
    expect(wrapper.text()).not.toContain('Restore “v1”?')

    // Undo goes through the same confirmation, aimed at the automatic snapshot.
    await button(wrapper, 'Undo restore').trigger('click')
    expect(wrapper.text()).toContain('Restore “Before restoring “v1””?')
  })

  it('shows a restore failure in the dialog and keeps it open', async () => {
    state.snapshots = [snapshot({ id: 1, label: 'v1' })]
    state.restore.mockRejectedValue(new ApiError('snapshot not found', 404))
    const wrapper = mountPanel()
    await button(wrapper, 'Restore').trigger('click')
    const restoreButtons = wrapper.findAll('button').filter((b) => b.text().trim() === 'Restore')
    await restoreButtons[restoreButtons.length - 1]!.trigger('click')
    await flushPromises()
    expect(wrapper.text()).toContain('snapshot not found')
    expect(wrapper.text()).toContain('Restore “v1”?')
  })

  it('deletes after an inline confirmation', async () => {
    state.snapshots = [snapshot({ id: 3, label: 'old' })]
    const wrapper = mountPanel()
    await wrapper.find('button[aria-label="Delete snapshot old"]').trigger('click')
    expect(state.remove).not.toHaveBeenCalled()
    expect(wrapper.text()).toContain('Delete this snapshot?')
    await button(wrapper, 'Delete').trigger('click')
    await flushPromises()
    expect(state.remove).toHaveBeenCalledWith({ game: 'mtg', deckId: 7, snapshotId: 3 })
  })

  it('words the diff by direction, lists missing cards, and says when nothing changed', async () => {
    state.snapshots = [snapshot({ id: 1, label: 'v1' })]
    state.diff = {
      snapshot: state.snapshots[0]!,
      diff: {
        base: { id: 7, name: 'Krenko', format: null, total_cards: 60 },
        other: { id: 7, name: 'Krenko', format: null, total_cards: 61 },
        summary: { added: 1, removed: 0, changed: 0, finish_changed: 0, unchanged: 59 },
        cards: [],
        sections: [
          {
            name: 'Main',
            base_section_id: -1,
            other_section_id: 10,
            is_maybeboard: false,
            unchanged: 59,
            entries: [
              {
                card: makeCard('sol', { name: 'Sol Ring' }),
                name: 'Sol Ring',
                change: 'added',
                base_quantity: 0,
                other_quantity: 1,
                delta: 1,
                base_foil_quantity: 0,
                other_foil_quantity: 0,
              },
            ],
          },
        ],
      },
      missing: [{ name: 'Gone Card', section: 'Main', quantity: 2, foil_quantity: 0 }],
    }
    const wrapper = mountPanel()
    await button(wrapper, 'Changes').trigger('click')
    expect(wrapper.text()).toContain('Changes since “v1”')
    expect(wrapper.text()).toContain('Added since this snapshot')
    expect(wrapper.text()).toContain('Sol Ring')
    expect(wrapper.find('[data-test="snapshot-missing"]').text()).toContain('2× Gone Card — Main')

    state.diff = {
      ...state.diff,
      diff: {
        ...state.diff.diff,
        summary: { added: 0, removed: 0, changed: 0, finish_changed: 0, unchanged: 60 },
        sections: [],
      },
      missing: [],
    }
    // Back to the list (the rows return), then the same snapshot's changes again.
    await button(wrapper, 'All snapshots').trigger('click')
    expect(wrapper.findAll('[data-test="snapshot-row"]')).toHaveLength(1)
    await button(wrapper, 'Changes').trigger('click')
    expect(wrapper.text()).toContain('No changes since this snapshot.')
    expect(wrapper.text()).toContain('no changes')
    expect(wrapper.find('[data-test="snapshot-missing"]').exists()).toBe(false)
  })
  it('keeps the diff layout across snapshots and lists every printing of a missing card', async () => {
    state.snapshots = [snapshot({ id: 1, label: 'v1' }), snapshot({ id: 2, label: 'v2' })]
    state.diff = {
      snapshot: state.snapshots[0]!,
      diff: {
        base: { id: 7, name: 'Krenko', format: null, total_cards: 60 },
        other: { id: 7, name: 'Krenko', format: null, total_cards: 60 },
        summary: { added: 0, removed: 0, changed: 0, finish_changed: 0, unchanged: 60 },
        cards: [],
        sections: [],
      },
      // One entry per printing: the same name twice in one section.
      missing: [
        { name: 'Gone Card', section: 'Main', quantity: 1, foil_quantity: 0 },
        { name: 'Gone Card', section: 'Main', quantity: 2, foil_quantity: 0 },
      ],
    }
    const wrapper = mountPanel()
    const changes = () => wrapper.findAll('button').filter((b) => b.text().trim() === 'Changes')
    await changes()[0]!.trigger('click')
    expect(wrapper.findAll('[data-test="snapshot-missing"] li')).toHaveLength(2)
    await button(wrapper, 'Whole deck').trigger('click')
    expect(button(wrapper, 'Whole deck').attributes('aria-pressed')).toBe('true')

    // Another snapshot remounts the changes view; the choice stays.
    await button(wrapper, 'All snapshots').trigger('click')
    await changes()[1]!.trigger('click')
    expect(wrapper.text()).toContain('Changes since “v2”')
    expect(button(wrapper, 'Whole deck').attributes('aria-pressed')).toBe('true')
  })
})
