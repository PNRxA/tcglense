import { beforeEach, describe, expect, it, vi } from 'vitest'
import { ref } from 'vue'
import { flushPromises, mount } from '@vue/test-utils'
import { createMemoryHistory, createRouter } from 'vue-router'
import type { CollectionSet } from '@/lib/api'
import { makeCardSet } from '@/test/fixtures'
import CollectionSetProgressView from '../CollectionSetProgressView.vue'

// The set-progress page over a controlled held-sets read: its states, the order in the URL, the
// filter, and what each tile says and links to.
const auth = vi.hoisted(() => ({ sessionResolved: true, isAuthenticated: true }))
vi.mock('@/stores/auth', () => ({ useAuthStore: () => auth }))
vi.mock('@/lib/seo', () => ({ usePageMeta: vi.fn<() => void>() }))
vi.mock('@/composables/useCatalog', () => ({ useGameName: () => ref('Magic') }))
vi.mock('@/composables/useCurrency', () => ({
  useCurrency: () => ({ formatUsd: (raw: string | null) => (raw ? `$${raw}` : null) }),
}))
const query = {
  data: ref<{ data: CollectionSet[] }>(),
  isPending: ref(false),
  isError: ref(false),
}
vi.mock('@/composables/useCollection', () => ({ useCollectionSetsQuery: () => query }))

const held = (code: string, name: string, owned: number, size: number, value: string | null) =>
  ({
    ...makeCardSet(code, { name, card_count: size }),
    owned_cards: owned,
    owned_copies: owned,
    owned_value_usd: value,
    owned_bulk_value_usd: null,
  }) as CollectionSet
const SETS = [
  held('big', 'Gamma', 40, 400, '9.00'),
  held('done', 'Beta', 10, 10, '50.00'),
  held('near', 'Alpha', 9, 10, null),
  held('tiny', 'Delta', 1, 300, null),
]

beforeEach(() => {
  Object.assign(auth, { sessionResolved: true, isAuthenticated: true })
  query.data.value = { data: SETS }
  query.isPending.value = false
  query.isError.value = false
})

async function render(path = '/collection/mtg/set-progress') {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:pathMatch(.*)*', component: { template: '<div />' } }],
  })
  await router.push(path)
  const wrapper = mount(CollectionSetProgressView, {
    props: { game: 'mtg' },
    global: {
      plugins: [router],
      stubs: {
        Select: {
          props: ['modelValue'],
          emits: ['update:modelValue'],
          template:
            '<select :value="modelValue" @change="$emit(\'update:modelValue\', $event.target.value)"><slot /></select>',
        },
        SelectTrigger: true,
        SelectValue: true,
        SelectContent: { template: '<slot />' },
        SelectItem: { props: ['value'], template: '<option :value="value"><slot /></option>' },
      },
    },
  })
  await flushPromises()
  const tiles = () => wrapper.findAll('li a')
  const names = () => tiles().map((tile) => tile.get('[title]').text())
  return { wrapper, router, tiles, names }
}
const FILTER = '[aria-label="Filter sets by name or code"]'

describe('CollectionSetProgressView', () => {
  it('shows every held set with how complete it is, linked to its cards', async () => {
    const { wrapper, tiles, names } = await render()
    expect(wrapper.get('h1').text()).toBe('Set progress')
    expect(wrapper.text()).toContain('4 sets started, 1 complete')
    expect(names()).toEqual(['Gamma', 'Beta', 'Alpha', 'Delta'])
    expect(tiles().map((tile) => tile.attributes('href'))).toEqual(
      ['big', 'done', 'near', 'tiny'].map((code) => `/collection/mtg/sets/${code}`),
    )
    const [big, done, near, tiny] = tiles().map((tile) => tile.text().replace(/\s+/g, ' '))
    expect(big).toContain('40 / 400 · 10%')
    expect(big).toContain('$9.00')
    expect(done).toContain('10 / 10 Complete')
    expect(near).toContain('9 / 10 · 90%')
    expect(near).not.toContain('Complete')
    expect(tiny).toContain('1 / 300 · <1%')
    expect(wrapper.findAll('nav a').map((a) => a.attributes('href'))).toEqual([
      '/collection',
      '/collection/mtg',
    ])
  })

  it('keeps the order in the URL, beside whatever else is there', async () => {
    const { wrapper, router, names } = await render('/collection/mtg/set-progress?x=1')
    await wrapper.get('select').setValue('closest')
    await flushPromises()
    expect(router.currentRoute.value.query).toEqual({ x: '1', sort: 'closest' })
    expect(names()).toEqual(['Alpha', 'Gamma', 'Delta', 'Beta'])
    await wrapper.get('select').setValue('cards')
    await flushPromises()
    expect(router.currentRoute.value.query).toEqual({ x: '1' })
  })

  it('opens in the order a link names, and in the default for one it does not know', async () => {
    expect((await render('/c?sort=name')).names()).toEqual(['Alpha', 'Beta', 'Delta', 'Gamma'])
    expect((await render('/c?sort=nope')).names()).toEqual(['Gamma', 'Beta', 'Alpha', 'Delta'])
  })

  it('filters by name or code, and forgets the filter in another game', async () => {
    const { wrapper, names } = await render()
    await wrapper.get(FILTER).setValue(' alp ')
    expect(names()).toEqual(['Alpha'])
    await wrapper.get(FILTER).setValue('zzz')
    expect(names()).toEqual([])
    expect(wrapper.text()).toContain('No sets match “zzz”.')
    await wrapper.setProps({ game: 'other' })
    expect(names()).toHaveLength(4)
  })

  it('asks a signed-out visitor to sign in, once the session has settled', async () => {
    Object.assign(auth, { sessionResolved: false, isAuthenticated: false })
    query.data.value = undefined
    query.isPending.value = true
    const waiting = (await render()).wrapper
    expect(waiting.text()).toContain('Loading your sets…')
    expect(waiting.text()).not.toContain('Sign in')
    auth.sessionResolved = true
    const { wrapper } = await render()
    expect(wrapper.text()).toContain('Sign in to view your collection')
    expect(wrapper.text()).not.toContain('Loading your sets…')
  })

  it('says a failed read failed, but keeps sets it already has', async () => {
    query.isError.value = true
    const stale = await render()
    expect(stale.names()).toHaveLength(4)
    expect(stale.wrapper.text()).toContain("Couldn't refresh")
    query.data.value = undefined
    const { wrapper } = await render()
    expect(wrapper.text()).toContain("Couldn't load sets. Please retry.")
    expect(wrapper.text()).not.toContain('No sets with collected cards yet.')
  })

  it('points an empty collection at the full set list', async () => {
    query.data.value = { data: [] }
    const { wrapper } = await render()
    expect(wrapper.text()).toContain('No sets with collected cards yet.')
    expect(wrapper.text()).not.toContain('started')
    expect(wrapper.find(FILTER).exists()).toBe(false)
    expect(wrapper.findAll('a').map((a) => a.attributes('href'))).toContain(
      '/collection/mtg?sets=all',
    )
  })
})
