import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, ref } from 'vue'
import { flushPromises, mount } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { ApiError, type Card } from '@/lib/api'
import type { SlipArtChoice } from '@/lib/printerSlips'
import { makeCard } from '@/test/fixtures'

// The custom token's art picker: opens on a search for the token's own name, one hit per
// artwork with the exact names first, and hands back the picked card — without ever submitting
// the print form it sits in.

const api = vi.hoisted(() => ({
  listCards: vi.fn<typeof import('@/lib/api').listCards>(),
  previewCards: vi.fn<typeof import('@/lib/api').previewCards>(),
}))
vi.mock('@/lib/api', async (original) => ({
  ...(await original<typeof import('@/lib/api')>()),
  ...api,
}))

const SlipArtPicker = (await import('@/components/printers/SlipArtPicker.vue')).default

const beast = makeCard('beast', {
  name: 'Beast',
  set_code: 'm11',
  set_name: 'Magic 2011',
  has_image: true,
})
const akroma = makeCard('akroma', { name: 'Akroma’s Beast', has_image: true })
const blank = makeCard('blank', { name: 'Beastless', has_image: false })

function page(cards: Card[], number = 1, has_more = false) {
  return { data: cards, page: number, page_size: 24, total: cards.length, has_more }
}

function mountPicker(suggestion = '') {
  const art = ref<SlipArtChoice | null>(null)
  const submit = vi.fn<(event: Event) => void>((event) => event.preventDefault())
  const escape = vi.fn<() => void>()
  const Host = defineComponent({
    setup: () => () =>
      h('form', { onSubmit: submit, onKeydown: escape }, [
        h(SlipArtPicker, {
          suggestion,
          modelValue: art.value,
          'onUpdate:modelValue': (next: SlipArtChoice | null) => (art.value = next),
        }),
      ]),
  })
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const wrapper = mount(Host, {
    attachTo: document.body,
    global: { plugins: [[VueQueryPlugin, { queryClient }]] },
  })
  const button = (text: string) => {
    const found = wrapper
      .findAll('button')
      .find((b) => b.text().includes(text) || b.attributes('aria-label') === text)
    if (!found) throw new Error(`no button ${text}: ${wrapper.text()}`)
    return found
  }
  const settle = async () => {
    // The debounce, then the queries' own zero-delay notifications.
    await vi.advanceTimersByTimeAsync(300)
    await vi.advanceTimersByTimeAsync(10)
    await flushPromises()
  }
  return { wrapper, art, submit, escape, button, settle }
}

beforeEach(() => {
  vi.useFakeTimers()
  api.previewCards.mockReset().mockResolvedValue({ data: [beast], has_more: false })
  api.listCards.mockReset().mockResolvedValue(page([akroma, beast, blank]))
})
afterEach(() => vi.useRealTimers())

describe('SlipArtPicker', () => {
  it('starts from the token’s name, exact names first, and keeps the pick', async () => {
    const { wrapper, art, submit, button, settle } = mountPicker('Beast')
    expect(api.listCards).not.toHaveBeenCalled()
    await button('Use a card’s art').trigger('click')
    await settle()
    const input = wrapper.get<HTMLInputElement>('input')
    expect(input.element.value).toBe('Beast')
    expect(document.activeElement).toBe(input.element)
    expect(api.listCards.mock.calls[0]![1]).toMatchObject({ q: '(Beast) unique:art', page: 1 })
    expect(api.previewCards.mock.calls[0]![1]).toMatchObject({ q: '!"Beast" unique:art' })

    // Exact first, each once, and nothing without an image.
    const hits = wrapper.findAll('li')
    expect(hits.map((hit) => hit.get('span[title]').text())).toEqual(['Beast', 'Akroma’s Beast'])
    expect(hits[0]!.get('img').attributes('src')).toContain('/cards/beast/image?size=art_crop')

    // Enter in the search must not print.
    const enter = new KeyboardEvent('keydown', { key: 'Enter', cancelable: true, bubbles: true })
    input.element.dispatchEvent(enter)
    expect(enter.defaultPrevented).toBe(true)
    await hits[0]!.get('button').trigger('click')
    expect(submit).not.toHaveBeenCalled()
    expect(art.value).toMatchObject({ game: 'mtg', cardId: 'beast', setName: 'Magic 2011' })
    await flushPromises()
    expect(wrapper.find('input').exists()).toBe(false)
    expect(wrapper.text()).toMatch(/M11 #\S+ · Magic 2011/)
    expect(document.activeElement).toBe(button('Change art').element)

    await button('Remove art').trigger('click')
    expect(art.value).toBeNull()
    await flushPromises()
    expect(document.activeElement).toBe(button('Use a card’s art').element)
    expect(submit).not.toHaveBeenCalled()
    wrapper.unmount()
  })

  it('reaches every artwork page by page', async () => {
    api.previewCards.mockResolvedValue({ data: [], has_more: false })
    api.listCards.mockImplementation(async (_game, params) =>
      params?.page === 1 ? page([akroma], 1, true) : page([beast], 2),
    )
    const { wrapper, button, settle } = mountPicker('Beast')
    await button('Use a card’s art').trigger('click')
    await settle()
    expect(wrapper.findAll('li')).toHaveLength(1)
    await button('Show more art').trigger('click')
    await settle()
    expect(wrapper.findAll('li')).toHaveLength(2)
    expect(wrapper.text()).not.toContain('Show more art')
    wrapper.unmount()
  })

  it('waits for two letters, and tells no match from a refused search', async () => {
    api.previewCards.mockResolvedValue({ data: [], has_more: false })
    api.listCards.mockResolvedValue(page([]))
    const { wrapper, button, settle } = mountPicker()
    await button('Use a card’s art').trigger('click')
    await settle()
    expect(wrapper.text()).toContain('at least two letters')
    expect(api.listCards).not.toHaveBeenCalled()
    await wrapper.get('input').setValue('zzz')
    await settle()
    expect(wrapper.text()).toContain('No art matches that.')
    api.listCards.mockRejectedValue(new ApiError('unknown search key "foo"', 422))
    await wrapper.get('input').setValue('foo:bar')
    await settle()
    expect(wrapper.get('[role="alert"]').text()).toContain('unknown search key')
    wrapper.unmount()
  })

  it('closes on Escape without the dialog hearing it', async () => {
    const { wrapper, escape, button, settle } = mountPicker('Beast')
    await button('Use a card’s art').trigger('click')
    await settle()
    await wrapper.get('input').trigger('keydown', { key: 'Escape' })
    expect(wrapper.find('input').exists()).toBe(false)
    expect(escape).not.toHaveBeenCalled()
    wrapper.unmount()
  })
})
