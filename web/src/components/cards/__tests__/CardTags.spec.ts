import { describe, it, expect } from 'vitest'

import { mount, RouterLinkStub } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import type { TagEntry, TagKind } from '@/lib/api'
import CardTags from '../CardTags.vue'

/** A tag entry with only the fields a test cares about spelled out. */
function tag(slug: string, count: number): TagEntry {
  return { slug, label: slug, count, description: null }
}

async function mountTags(kind: TagKind, id: string, tags: TagEntry[]) {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  // Seed the cache so the tags are available synchronously (no network in tests).
  queryClient.setQueryData(['card-tags', kind, 'mtg', id], { data: tags })
  return mount(CardTags, {
    props: { game: 'mtg', id, kind },
    global: {
      plugins: [[VueQueryPlugin, { queryClient }]],
      stubs: { RouterLink: RouterLinkStub },
    },
  })
}

describe.each([
  { kind: 'art' as const, title: 'Artwork tags', key: 'art', unit: 'artworks' },
  { kind: 'oracle' as const, title: 'Function tags', key: 'otag', unit: 'cards' },
])('CardTags ($kind)', ({ kind, title, key, unit }) => {
  it('shows the first tags and reveals the rest behind "show more"', async () => {
    // 12 tags: the first 10 show, the last 2 hide behind the toggle.
    const tags = Array.from({ length: 12 }, (_, i) => tag(`tag-${i}`, i + 1))
    const wrapper = await mountTags(kind, 'dummy-dmb-0080', tags)

    expect(wrapper.text()).toContain(title)
    expect(wrapper.findAllComponents(RouterLinkStub)).toHaveLength(10)
    expect(wrapper.text()).toContain('Show all tags (2 more)')
    expect(wrapper.text()).not.toContain('tag-11')

    await wrapper.get('button[aria-expanded]').trigger('click')
    expect(wrapper.findAllComponents(RouterLinkStub)).toHaveLength(12)
    expect(wrapper.text()).toContain('tag-11')
    expect(wrapper.text()).toContain('Show fewer tags')
  })

  it('offers no toggle when every tag already fits', async () => {
    const wrapper = await mountTags(kind, 'dummy-dmb-0081', [tag('squirrel', 23), tag('ramp', 190)])
    expect(wrapper.findAllComponents(RouterLinkStub)).toHaveLength(2)
    expect(wrapper.find('button[aria-expanded]').exists()).toBe(false)
  })

  it(`links each tag to its \`${key}:\` card search`, async () => {
    const wrapper = await mountTags(kind, 'dummy-dmb-0082', [tag('mountain-range', 400)])
    const link = wrapper.getComponent(RouterLinkStub)
    expect(link.props('to')).toEqual({
      path: '/cards/mtg/cards',
      query: { q: `${key}:mountain-range` },
    })
  })

  it(`spells out that the count is ${unit}, not a result count`, async () => {
    const wrapper = await mountTags(kind, 'dummy-dmb-0083', [tag('ramp', 1234)])
    expect(wrapper.find(`[title="${(1234).toLocaleString()} ${unit} tagged ramp"]`).exists()).toBe(
      true,
    )
  })

  it('renders nothing when the card has no tags of the kind', async () => {
    const wrapper = await mountTags(kind, 'dummy-dmb-0001', [])
    expect(wrapper.text()).not.toContain(title)
    expect(wrapper.find('div').exists()).toBe(false)
  })
})

describe('CardTags', () => {
  it('keeps the two vocabularies in separate caches', async () => {
    // Both panels mount on the same card page with the same game/id; a shared query key
    // would show one vocabulary's tags under the other's heading.
    const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    queryClient.setQueryData(['card-tags', 'art', 'mtg', 'x'], { data: [tag('squirrel', 1)] })
    queryClient.setQueryData(['card-tags', 'oracle', 'mtg', 'x'], { data: [tag('ramp', 1)] })
    const mountKind = (kind: TagKind) =>
      mount(CardTags, {
        props: { game: 'mtg', id: 'x', kind },
        global: {
          plugins: [[VueQueryPlugin, { queryClient }]],
          stubs: { RouterLink: RouterLinkStub },
        },
      })
    const art = mountKind('art')
    const oracle = mountKind('oracle')
    expect(art.text()).toContain('squirrel')
    expect(art.text()).not.toContain('ramp')
    expect(oracle.text()).toContain('ramp')
    expect(oracle.text()).not.toContain('squirrel')
  })
})
