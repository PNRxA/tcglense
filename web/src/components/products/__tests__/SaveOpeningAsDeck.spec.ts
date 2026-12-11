import { describe, it, expect, vi, beforeEach } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { createMemoryHistory, createRouter } from 'vue-router'
import { ApiError } from '@/lib/api'
import { useAuthStore } from '@/stores/auth'
import SaveOpeningAsDeck from '../SaveOpeningAsDeck.vue'

// The "Save as deck" action under the pack opener (issue #763): only for a signed-in visitor
// and an opening that names its seed; it sends the shown run's own seed + copies, navigates to
// the new deck, words itself as one simulated opening of cards the visitor doesn't own, and
// turns a refusal into a sentence.
const mutation = vi.hoisted(() => ({
  mutateAsync: vi.fn<(vars: unknown) => Promise<unknown>>(),
  pending: false,
}))

vi.mock('@/composables/useDecks', async () => {
  const { computed } = await import('vue')
  return {
    useDeckFromOpeningMutation: () => ({
      mutateAsync: mutation.mutateAsync,
      isPending: computed(() => mutation.pending),
    }),
  }
})

function makeRouter() {
  return createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/', component: { template: '<div />' } },
      { path: '/decks/:game/:id', component: { template: '<div />' } },
    ],
  })
}

async function mountWith(
  props: { seed: number | null; copies?: number; disabled?: boolean },
  signedIn = true,
) {
  const pinia = createPinia()
  setActivePinia(pinia)
  const auth = useAuthStore()
  auth.sessionResolved = true
  if (signedIn) auth.accessToken = 'token'
  const router = makeRouter()
  await router.push('/')
  await router.isReady()
  const wrapper = mount(SaveOpeningAsDeck, {
    props: { game: 'mtg', productId: '900001', copies: 1, ...props },
    global: { plugins: [pinia, router] },
  })
  return { wrapper, router }
}

describe('SaveOpeningAsDeck', () => {
  beforeEach(() => {
    mutation.mutateAsync.mockReset()
    mutation.pending = false
  })

  it('is hidden from a signed-out visitor', async () => {
    const { wrapper } = await mountWith({ seed: 7 }, false)
    expect(wrapper.find('button').exists()).toBe(false)
  })

  it('is hidden while the opening has no seed', async () => {
    const { wrapper } = await mountWith({ seed: null })
    expect(wrapper.find('button').exists()).toBe(false)
  })

  it('words the pool as one simulated opening of cards not owned', async () => {
    const { wrapper } = await mountWith({ seed: 7 })
    const text = wrapper.text()
    expect(text).toContain('Save as deck')
    expect(text).toContain('simulated opening')
    expect(text).toContain('not a real copy')
    expect(text).toContain('not cards you own')
    expect(text).toContain('nothing is added to your collection')
  })

  it("saves the shown run's seed and copies and goes to the new deck", async () => {
    mutation.mutateAsync.mockResolvedValue({ deck: { id: 42, game: 'mtg' }, opening: {} })
    const { wrapper, router } = await mountWith({ seed: 1234, copies: 6 })
    await wrapper.find('button').trigger('click')
    await flushPromises()
    expect(mutation.mutateAsync).toHaveBeenCalledWith({
      game: 'mtg',
      body: { product_id: '900001', seed: 1234, copies: 6 },
    })
    expect(router.currentRoute.value.fullPath).toBe('/decks/mtg/42')
  })

  it('shows the server refusal as a sentence', async () => {
    mutation.mutateAsync.mockRejectedValue(
      new ApiError('you can have at most 1000 decks per game', 422),
    )
    const { wrapper } = await mountWith({ seed: 1 })
    await wrapper.find('button').trigger('click')
    await flushPromises()
    expect(wrapper.find('[role="alert"]').text()).toBe('you can have at most 1000 decks per game')
  })

  it('stays disabled until the lazily-loaded deck page has been reached', async () => {
    mutation.mutateAsync.mockResolvedValue({ deck: { id: 42, game: 'mtg' }, opening: {} })
    const pinia = createPinia()
    setActivePinia(pinia)
    const auth = useAuthStore()
    auth.sessionResolved = true
    auth.accessToken = 'token'
    // The deck route's chunk loads only when told to — the window a second click used to hit.
    let loadChunk!: () => void
    const chunk = new Promise<{ template: string }>((resolve) => {
      loadChunk = () => resolve({ template: '<div />' })
    })
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [
        { path: '/', component: { template: '<div />' } },
        { path: '/decks/:game/:id', component: () => chunk },
      ],
    })
    await router.push('/')
    await router.isReady()
    const wrapper = mount(SaveOpeningAsDeck, {
      props: { game: 'mtg', productId: '900001', seed: 7, copies: 1 },
      global: { plugins: [pinia, router] },
    })

    const button = wrapper.find('button')
    await button.trigger('click')
    // A second click in the same tick, before any re-render, is ignored too.
    await button.trigger('click')
    await flushPromises()
    expect(mutation.mutateAsync).toHaveBeenCalledTimes(1)
    expect(router.currentRoute.value.fullPath).toBe('/')
    expect(button.attributes('disabled')).toBeDefined()
    expect(button.text()).toBe('Saving…')
    await button.trigger('click')
    expect(mutation.mutateAsync).toHaveBeenCalledTimes(1)

    loadChunk()
    await flushPromises()
    expect(router.currentRoute.value.fullPath).toBe('/decks/mtg/42')
    expect(mutation.mutateAsync).toHaveBeenCalledTimes(1)
  })

  it('becomes usable again after a failed save', async () => {
    mutation.mutateAsync.mockRejectedValueOnce(new ApiError('slow down', 429))
    const { wrapper } = await mountWith({ seed: 3 })
    await wrapper.find('button').trigger('click')
    await flushPromises()
    const button = wrapper.find('button')
    expect(button.attributes('disabled')).toBeUndefined()
    expect(button.text()).toBe('Save as deck')

    mutation.mutateAsync.mockResolvedValue({ deck: { id: 5, game: 'mtg' }, opening: {} })
    await button.trigger('click')
    await flushPromises()
    expect(mutation.mutateAsync).toHaveBeenCalledTimes(2)
  })

  it('waits while the opener is mid-deal', async () => {
    const { wrapper } = await mountWith({ seed: 1, disabled: true })
    expect(wrapper.find('button').attributes('disabled')).toBeDefined()
  })
})
