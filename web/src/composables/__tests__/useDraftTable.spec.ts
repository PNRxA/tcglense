import { beforeEach, describe, expect, it, vi } from 'vitest'
import { nextTick, ref } from 'vue'
import { ApiError, type Card, type DraftSessionView } from '@/lib/api'
import { useDraftTable } from '../useDraftTable'

// The draft page's engine: a pick echoes the session's pick number and the chosen index,
// announces what was taken, clears the selection when the next pack lands, and turns a 409
// (a stale tab) into a sentence rather than a thrown error.

const state = vi.hoisted(() => ({
  view: null as unknown as import('vue').Ref<DraftSessionView | undefined>,
  mutateAsync: null as unknown as (...args: unknown[]) => Promise<DraftSessionView>,
}))

vi.mock('@/composables/useDraft', async () => {
  const { computed, ref } = await import('vue')
  return {
    useDraftSessionQuery: () => ({ data: state.view, isPending: ref(false), error: ref(null) }),
    usePickDraftCard: () => ({
      mutateAsync: (...args: unknown[]) => state.mutateAsync(...args),
      isPending: computed(() => false),
    }),
  }
})

function session(over: Partial<DraftSessionView> = {}): DraftSessionView {
  const card = (name: string) => ({ card: { id: name, name } as Card, foil: false })
  return {
    id: 7,
    game: 'mtg',
    product_id: '900002',
    product_name: 'Dummy Play Booster',
    seed: 1,
    players: 2,
    packs_per_player: 1,
    status: 'drafting',
    round: 1,
    pick_number: 3,
    pick_in_round: 3,
    passing: 'left',
    pack: [card('Lightning Bolt'), card('Counterspell')],
    picks: [],
    deck: null,
    bots: [],
    deck_id: null,
    created_at: '',
    updated_at: '',
    ...over,
  }
}

describe('useDraftTable', () => {
  beforeEach(() => {
    state.view = ref(session())
    state.mutateAsync = vi.fn<() => Promise<DraftSessionView>>(async () =>
      session({ pick_number: 4 }),
    )
  })

  it('picks the selected card with the current pick number and announces it', async () => {
    const table = useDraftTable(ref('mtg'), ref(7))
    table.select(1)
    expect(table.selected.value).toBe(1)
    await table.confirm()
    expect(state.mutateAsync).toHaveBeenCalledWith({
      game: 'mtg',
      id: 7,
      pickNumber: 3,
      index: 1,
    })
    expect(table.announcement.value).toBe('Pick 3: you picked Counterspell.')
  })

  it('announces a second pick of the same card as new text', async () => {
    const table = useDraftTable(ref('mtg'), ref(7))
    await table.confirm(1)
    const first = table.announcement.value
    state.view.value = session({ pick_number: 4 })
    await nextTick()
    await table.confirm(1)
    expect(table.announcement.value).toBe('Pick 4: you picked Counterspell.')
    expect(table.announcement.value).not.toBe(first)
  })

  it('drops the selection when the next pack lands', async () => {
    const table = useDraftTable(ref('mtg'), ref(7))
    table.select(0)
    state.view.value = session({ pick_number: 4 })
    await nextTick()
    expect(table.selected.value).toBeNull()
  })

  it('ignores an out-of-range selection and a confirm with nothing selected', async () => {
    const table = useDraftTable(ref('mtg'), ref(7))
    table.select(5)
    expect(table.selected.value).toBeNull()
    await table.confirm()
    expect(state.mutateAsync).not.toHaveBeenCalled()
  })

  it('explains a stale pick (409) instead of throwing', async () => {
    state.mutateAsync = vi.fn<() => Promise<DraftSessionView>>(async () => {
      throw new ApiError('stale pick', 409)
    })
    const table = useDraftTable(ref('mtg'), ref(7))
    await table.confirm(0)
    expect(table.error.value).toMatch(/already moved on/)
    expect(table.announcement.value).toBe('')
  })

  it('does not pick from a finished draft', async () => {
    state.view.value = session({ status: 'complete', pack: [] })
    const table = useDraftTable(ref('mtg'), ref(7))
    await table.confirm(0)
    expect(state.mutateAsync).not.toHaveBeenCalled()
  })
})
