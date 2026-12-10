import { beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, type Ref } from 'vue'
import { flushPromises, mount } from '@vue/test-utils'
import { createMemoryHistory, createRouter } from 'vue-router'
import type { Deck, DeckFolder, SharedCard, SharedCards, SharedCardsScope } from '@/lib/api'

// The shared-cards page (issue #762): its states, and the scope as it rides the URL. The read
// is mocked (capturing the scope ref and the `enabled` gate it was handed); the scope engine
// (`useSharedScope`) runs for real against a memory router.
const state = vi.hoisted(() => ({
  scope: null as Ref<SharedCardsScope> | null,
  enabled: null as Ref<boolean> | null,
  response: null as SharedCards | null,
  loadingError: false,
  errorStatus: 0,
  decks: [] as Deck[],
  folders: [] as DeckFolder[],
}))

vi.mock('@/composables/useCatalog', async () => {
  const { ref: vueRef } = await import('vue')
  return { useGamesQuery: () => ({ data: vueRef({ data: [{ id: 'mtg', name: 'Magic' }] }) }) }
})

vi.mock('@/composables/useSharedCards', async () => {
  const { ref: vueRef } = await import('vue')
  return {
    useSharedCardsQuery: (
      _game: unknown,
      scope: Ref<SharedCardsScope>,
      opts: { enabled: Ref<boolean> },
    ) => {
      state.scope = scope
      state.enabled = opts.enabled
      return {
        data: vueRef(state.response),
        error: vueRef(state.errorStatus ? { status: state.errorStatus } : null),
        isPending: vueRef(false),
        isLoadingError: vueRef(state.loadingError),
        isRefetchError: vueRef(false),
      }
    },
  }
})

vi.mock('@/composables/useDecks', async () => {
  const { ref: vueRef } = await import('vue')
  return {
    useDecksQuery: () => ({ data: vueRef({ data: state.decks }) }),
    useFoldersQuery: () => ({ data: vueRef({ data: state.folders }) }),
  }
})

vi.mock('@/stores/auth', () => ({
  useAuthStore: () => ({ sessionResolved: true, isAuthenticated: true }),
}))

vi.mock('@/lib/seo', () => ({ usePageMeta: vi.fn<() => void>() }))

import DeckSharedView from '../DeckSharedView.vue'

const CardTileStub = defineComponent({
  props: ['card', 'game'],
  template: '<div class="card-tile">{{ card.name }}<slot name="badge" /></div>',
})
const SelectStub = defineComponent({
  props: { modelValue: { type: String, required: true } },
  emits: ['update:modelValue'],
  setup(props, { emit, slots }) {
    return () =>
      h(
        'select',
        {
          'data-test': 'scope',
          value: props.modelValue,
          onChange: (e: Event) => emit('update:modelValue', (e.target as HTMLSelectElement).value),
        },
        slots.default?.(),
      )
  },
})
const SelectItemStub = defineComponent({
  props: { value: { type: String, required: true } },
  setup(props, { slots }) {
    return () => h('option', { value: props.value }, slots.default?.())
  },
})
const Passthrough = defineComponent({
  setup(_, { slots }) {
    return () => slots.default?.()
  },
})

function deck(id: number, name: string): Deck {
  return { id, name } as Deck
}

const sol: SharedCard = {
  card: { id: 'sol-a', name: 'Sol Ring' } as SharedCard['card'],
  owned: 1,
  required: 3,
  short_by: 2,
  decks: [
    { id: 1, name: 'Goblins', quantity: 2, card_ids: ['sol-a'] },
    { id: 2, name: 'Elves', quantity: 1, card_ids: ['sol-b'] },
  ],
}

function response(over: Partial<SharedCards> = {}): SharedCards {
  return {
    data: [sol],
    totals: { cards: 1, copies_short: 2 },
    deck_count: 3,
    folder: null,
    ...over,
  }
}

async function mountAt(path = '/decks/mtg/shared') {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:pathMatch(.*)*', component: Passthrough }],
  })
  await router.push(path)
  await router.isReady()
  const wrapper = mount(DeckSharedView, {
    props: { game: 'mtg' },
    global: {
      plugins: [router],
      stubs: {
        CardTile: CardTileStub,
        LoadingRow: Passthrough,
        Select: SelectStub,
        SelectItem: SelectItemStub,
        SelectTrigger: Passthrough,
        SelectContent: Passthrough,
        SelectValue: Passthrough,
      },
    },
  })
  await flushPromises()
  return { wrapper, router }
}

beforeEach(() => {
  state.response = response()
  state.loadingError = false
  state.errorStatus = 0
  state.decks = [deck(1, 'Goblins'), deck(2, 'Elves'), deck(3, 'Zombies')]
  state.folders = [{ id: 4, name: 'Game night' } as DeckFolder]
})

describe('DeckSharedView', () => {
  it('lists each contended card with its counts and the decks fighting over it', async () => {
    const { wrapper } = await mountAt()
    expect(state.scope?.value).toEqual({ kind: 'all' })
    const text = wrapper.text()
    expect(text).toContain('1 card · 2 copies short across 3 decks')
    expect(text).toContain('Sol Ring')
    expect(text).toContain('2 short')
    expect(text).toContain('decks run 3 · own 1')
    expect(text).toContain('Goblins ×2')
    expect(text).toContain('Elves ×1')
    // The rules, stated on the page.
    expect(text).toContain('Any printing counts, and regular and foil copies count together.')
    expect(text).toContain('Maybeboards are left out; sideboards count.')
    const hrefs = wrapper.findAll('a').map((a) => a.attributes('href'))
    expect(hrefs).toContain('/decks/mtg/1')
    expect(hrefs).toContain('/decks/mtg/2')
    expect(hrefs).toContain('/decks/mtg/needed')
  })

  it('says nothing is fighting over copies when the list is empty', async () => {
    state.response = response({ data: [], totals: { cards: 0, copies_short: 0 } })
    const { wrapper } = await mountAt()
    expect(wrapper.text()).toContain('No card is fighting over copies')
  })

  it('explains a scope of fewer than two decks', async () => {
    state.response = response({ data: [], totals: { cards: 0, copies_short: 0 }, deck_count: 1 })
    const { wrapper } = await mountAt()
    expect(wrapper.text()).toContain('you have one Magic deck so far')

    state.response = response({
      data: [],
      totals: { cards: 0, copies_short: 0 },
      deck_count: 1,
      folder: { id: 4, name: 'Game night' },
    })
    const folder = await mountAt('/decks/mtg/shared?folder=4')
    expect(folder.wrapper.text()).toContain('Game night holds fewer than two decks')
  })

  it('reads a folder scope from the URL and pushes a new one from the picker', async () => {
    const { wrapper, router } = await mountAt('/decks/mtg/shared?folder=4')
    expect(state.scope?.value).toEqual({ kind: 'folder', id: 4 })
    const picker = wrapper.get('[data-test="scope"]')
    await picker.setValue('all')
    await flushPromises()
    expect(router.currentRoute.value.query).toEqual({})
    expect(state.scope?.value).toEqual({ kind: 'all' })
  })

  it('waits for a pick, then scopes to the ticked decks in the URL', async () => {
    const { wrapper, router } = await mountAt()
    await wrapper.get('[data-test="scope"]').setValue('decks')
    // Nothing ticked yet: the read waits rather than answering for every deck.
    expect(state.enabled?.value).toBe(false)
    expect(wrapper.text()).toContain('Pick two or more decks')

    const chip = (name: string) => wrapper.findAll('button').find((b) => b.text() === name)!
    await chip('Goblins').trigger('click')
    await flushPromises()
    await chip('Zombies').trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.query).toEqual({ decks: '1,3' })
    expect(state.scope?.value).toEqual({ kind: 'decks', ids: [1, 3] })
    expect(state.enabled?.value).toBe(true)
    expect(chip('Goblins').attributes('aria-pressed')).toBe('true')
    expect(chip('Elves').attributes('aria-pressed')).toBe('false')
  })

  it('leaves a folder scope for a pick, and Back returns to the folder', async () => {
    const { wrapper, router } = await mountAt('/decks/mtg/shared?folder=4')
    const picker = wrapper.get('[data-test="scope"]')
    await picker.setValue('decks')
    await flushPromises()
    // The folder is gone from the URL, the picker reads "Choose decks", the chips render and
    // the read waits for a pick.
    expect(router.currentRoute.value.query).toEqual({})
    expect((picker.element as HTMLSelectElement).value).toBe('decks')
    expect(state.enabled?.value).toBe(false)
    expect(wrapper.text()).toContain('Pick two or more decks')
    const chip = (name: string) => wrapper.findAll('button').find((b) => b.text() === name)
    expect(chip('Goblins')).toBeDefined()

    await chip('Goblins')!.trigger('click')
    await flushPromises()
    await chip('Elves')!.trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.query).toEqual({ decks: '1,2' })
    expect(state.enabled?.value).toBe(true)

    // The pick took over the entry that held the empty pick: Back is the folder again.
    router.back()
    await flushPromises()
    expect(router.currentRoute.value.query).toEqual({ folder: '4' })
    expect(state.scope?.value).toEqual({ kind: 'folder', id: 4 })
    expect(state.enabled?.value).toBe(true)
    expect(wrapper.find('[role="group"]').exists()).toBe(false)
  })

  it('ends an empty pick when history moves', async () => {
    const { wrapper, router } = await mountAt()
    await wrapper.get('[data-test="scope"]').setValue('decks')
    const chip = (name: string) => wrapper.findAll('button').find((b) => b.text() === name)!
    await chip('Goblins').trigger('click')
    await flushPromises()
    // Unticking the last deck keeps the pick open, waiting…
    await chip('Goblins').trigger('click')
    await flushPromises()
    expect(router.currentRoute.value.query).toEqual({})
    expect(state.enabled?.value).toBe(false)
    // …but Back to the all-decks entry before the pick shows every deck again.
    router.back()
    await flushPromises()
    expect(state.enabled?.value).toBe(true)
    expect(wrapper.text()).not.toContain('Pick two or more decks')
    expect((wrapper.get('[data-test="scope"]').element as HTMLSelectElement).value).toBe('all')
  })

  it('words a foreign folder as not yours, not as an outage', async () => {
    state.response = null
    state.loadingError = true
    state.errorStatus = 404
    const { wrapper } = await mountAt('/decks/mtg/shared?folder=99')
    expect(wrapper.text()).toContain("That folder isn't one of yours.")
  })
})
