import { beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, nextTick, ref } from 'vue'
import { mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { useScanDestinationChoice } from '@/composables/scan/useScanDestinationChoice'
import { useScanPreferencesStore } from '@/stores/scanPreferences'

const m = vi.hoisted(() => ({
  query: {} as Record<string, unknown>,
  replace: vi.fn<(to: unknown) => Promise<void>>(),
  binders: {} as Record<string, unknown>,
  decks: {} as Record<string, unknown>,
}))

vi.mock('vue-router', () => ({
  useRoute: () => ({ query: m.query }),
  useRouter: () => ({ replace: m.replace }),
}))
vi.mock('@/composables/binderQueries', () => ({ useBindersQuery: () => m.binders }))
vi.mock('@/composables/useDecks', () => ({ useDecksQuery: () => m.decks }))

function list(data: Array<{ id: number }>, loaded = true) {
  return {
    data: ref(loaded ? { data } : undefined),
    isSuccess: ref(loaded),
    isPending: ref(!loaded),
  }
}

function mountChoice() {
  let choice!: ReturnType<typeof useScanDestinationChoice>
  mount(
    defineComponent({
      setup() {
        choice = useScanDestinationChoice(ref('mtg'))
        return () => null
      },
    }),
  )
  return choice
}

beforeEach(() => {
  localStorage.clear()
  setActivePinia(createPinia())
  for (const key of Object.keys(m.query)) delete m.query[key]
  m.replace.mockReset()
  m.replace.mockResolvedValue(undefined)
  Object.assign(m.binders, list([{ id: 3 }]))
  Object.assign(m.decks, list([{ id: 5 }]))
})

describe('useScanDestinationChoice', () => {
  it('starts from a deep link over the remembered destination', () => {
    useScanPreferencesStore().setDestination({ kind: 'wishlist' })
    m.query.to = 'binder:3:gaps'
    expect(mountChoice().key.value).toEqual({ kind: 'binder', binderId: 3, gapsOnly: true })
  })

  it('restores the remembered destination without a deep link', () => {
    useScanPreferencesStore().setDestination({ kind: 'deck', deckId: 5 })
    expect(mountChoice().key.value).toEqual({ kind: 'deck', deckId: 5 })
  })

  it('honours an explicit ?to=collection over a remembered binder or deck', () => {
    useScanPreferencesStore().setDestination({ kind: 'deck', deckId: 5 })
    m.query.to = 'collection'
    expect(mountChoice().key.value).toEqual({ kind: 'collection' })
  })

  it('writes the collection back as an explicit key, once, without stripping it', async () => {
    useScanPreferencesStore().setDestination({ kind: 'deck', deckId: 5 })
    m.query.to = 'deck:5'
    const choice = mountChoice()
    choice.key.value = { kind: 'collection' }
    await nextTick()
    expect(m.replace).toHaveBeenCalledExactlyOnceWith({ query: { to: 'collection' } })
    expect(useScanPreferencesStore().lastDestination).toBe('collection')

    // Already in the URL: no second replace (no loop).
    m.replace.mockClear()
    m.query.to = 'collection'
    choice.key.value = { kind: 'collection' }
    await nextTick()
    expect(m.replace).not.toHaveBeenCalled()
  })

  it('flags a binder or deck the loaded lists do not have', () => {
    m.query.to = 'deck:99'
    expect(mountChoice().invalid.value).toBe(true)
  })

  it('does not judge a key before its list has loaded', () => {
    Object.assign(m.binders, list([], false))
    m.query.to = 'binder:99'
    expect(mountChoice().invalid.value).toBe(false)
  })

  it('mirrors a change into the preference and the URL', async () => {
    const choice = mountChoice()
    choice.key.value = { kind: 'deck', deckId: 5 }
    await nextTick()
    expect(useScanPreferencesStore().lastDestination).toBe('deck:5')
    expect(m.replace).toHaveBeenCalledWith({ query: { to: 'deck:5' } })
  })
})
