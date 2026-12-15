import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'
import { createPinia } from 'pinia'
import type { CollectionVisibility } from '@/lib/api'
import { binderSharePath } from '@/lib/binder'

// The Share menu must never tell the owner of a public collection that it is private while the
// visibility is still loading (or failed to load), must copy the link once the data lands if it
// was opened early, and must say so when the open-time copy is refused — the link is then only
// in the visibility control's field.

const visibilityState = vi.hoisted(() => ({
  data: null as null | { value: CollectionVisibility | undefined },
  isError: null as null | { value: boolean },
}))

vi.mock('@/composables/useCollectionVisibility', async () => {
  const { ref } = await import('vue')
  return {
    useCollectionVisibilityQuery: () => {
      const data = ref<CollectionVisibility | undefined>(undefined)
      const isError = ref(false)
      visibilityState.data = data
      visibilityState.isError = isError
      return { data, isError, isPending: ref(true), isFetching: ref(false) }
    },
  }
})

vi.mock('@/composables/useCatalog', async () => {
  const { computed } = await import('vue')
  return { useGameName: () => computed(() => 'Magic') }
})

import BinderShareMenu from '../BinderShareMenu.vue'

const writeText = vi.fn<(text: string) => Promise<void>>()

function resolveAs(isPublic: boolean) {
  visibilityState.data!.value = {
    public: isPublic,
    handle: 'alice-0001',
  } as unknown as CollectionVisibility
}

async function mountAndOpen() {
  const wrapper = mount(BinderShareMenu, {
    props: { game: 'mtg', sort: 'set' },
    attachTo: document.body,
    global: {
      plugins: [createPinia()],
      stubs: { CollectionVisibilityControl: { template: '<div data-stub="visibility" />' } },
    },
  })
  await wrapper.get('button').trigger('click')
  await flushPromises()
  return wrapper
}

const text = () => document.body.textContent ?? ''

describe('BinderShareMenu', () => {
  beforeEach(() => {
    document.body.innerHTML = ''
    writeText.mockReset().mockResolvedValue(undefined)
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true })
  })

  afterEach(() => {
    document.body.innerHTML = ''
  })

  it('shows a neutral line while loading, then copies once the data resolves as public', async () => {
    await mountAndOpen()
    expect(text()).toContain('Checking your sharing settings')
    expect(text()).not.toContain('private')
    expect(writeText).not.toHaveBeenCalled()

    resolveAs(true)
    await flushPromises()
    expect(writeText).toHaveBeenCalledExactlyOnceWith(`${window.location.origin}/u/alice-0001/mtg${binderSharePath('set')}`)
    expect(text()).toContain('Link copied to clipboard.')
    expect(text()).not.toContain('private')
  })

  it('explains a private collection only once the data says so, and copies nothing', async () => {
    await mountAndOpen()
    resolveAs(false)
    await flushPromises()
    expect(text()).toContain('Your collection is private')
    expect(writeText).not.toHaveBeenCalled()
  })

  it('says the settings failed to load rather than calling the collection private', async () => {
    await mountAndOpen()
    visibilityState.isError!.value = true
    await flushPromises()
    expect(text()).toContain("Couldn't load your sharing settings")
    expect(text()).not.toContain('private')
    expect(document.body.querySelector('[data-stub="visibility"]')).toBeNull()
  })

  it('points at the link field when the clipboard refuses the open-time copy', async () => {
    writeText.mockRejectedValue(new Error('denied'))
    await mountAndOpen()
    resolveAs(true)
    await flushPromises()
    expect(text()).toContain("Couldn't copy the link automatically")
    expect(document.body.querySelector('[data-stub="visibility"]')).not.toBeNull()
  })
})
