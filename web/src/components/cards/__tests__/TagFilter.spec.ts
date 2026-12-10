import { describe, it, expect, afterEach } from 'vitest'

import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import type { TagKind } from '@/lib/api'
import TagFilter from '../TagFilter.vue'

let wrapper: VueWrapper | undefined

afterEach(() => {
  wrapper?.unmount()
  wrapper = undefined
})

/** Mount the (closed-browser) filter over `modelValue` — nothing here reaches the network:
 * suggestions only query past two typed characters and the browser only while open. */
async function mountFilter(kind: TagKind, modelValue: string) {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  wrapper = mount(TagFilter, {
    props: { game: 'mtg', kind, modelValue },
    global: { plugins: [[VueQueryPlugin, { queryClient }]] },
  })
  await flushPromises()
  return wrapper
}

describe.each([
  {
    kind: 'art' as const,
    label: 'Art tags',
    noun: 'art tag',
    placeholder: 'e.g. squirrel',
    query: 'bolt art:squirrel atag:"night sky" otag:ramp',
    chips: ['squirrel', 'night-sky'],
    removed: 'bolt atag:"night sky" otag:ramp',
    typed: 'Mountain Range',
    added: 'otag:ramp art:mountain-range',
  },
  {
    kind: 'oracle' as const,
    label: 'Function tags',
    noun: 'function tag',
    placeholder: 'e.g. ramp',
    query: 'bolt otag:squirrel function:"card draw" art:ramp',
    chips: ['squirrel', 'card-draw'],
    removed: 'bolt function:"card draw" art:ramp',
    typed: 'Mana Rock',
    added: 'art:ramp otag:mana-rock',
  },
])(
  'TagFilter ($kind)',
  ({ kind, label, noun, placeholder, query, chips, removed, typed, added }) => {
    it('labels the control for its vocabulary', async () => {
      const filter = await mountFilter(kind, '')
      expect(filter.find('label').text()).toBe(label)
      expect(filter.get('input').attributes('placeholder')).toBe(placeholder)
    })

    it("shows one chip per own-vocabulary token, ignoring the other kind's", async () => {
      const filter = await mountFilter(kind, query)
      const chipLabels = filter.findAll('button[aria-label^="Remove"]')
      expect(chipLabels.map((b) => b.attributes('aria-label'))).toEqual(
        chips.map((c) => `Remove ${noun} ${c}`),
      )
    })

    it('removes a chip by its verbatim token', async () => {
      const filter = await mountFilter(kind, query)
      await filter.get(`button[aria-label="Remove ${noun} ${chips[0]}"]`).trigger('click')
      expect(filter.emitted('update:modelValue')?.slice(-1)[0]).toEqual([removed])
    })

    it('adds a typed tag, slug-normalised, under its canonical key on Enter', async () => {
      const filter = await mountFilter(kind, kind === 'art' ? 'otag:ramp' : 'art:ramp')
      const input = filter.get('input')
      await input.setValue(typed)
      await input.trigger('keydown', { key: 'Enter' })
      expect(filter.emitted('update:modelValue')?.slice(-1)[0]).toEqual([added])
    })
  },
)
