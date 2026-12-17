import { describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import { createMemoryHistory, createRouter } from 'vue-router'
import type { ArtistRow } from '@/lib/api'
import ArtistLeaderboardRow from '../ArtistLeaderboardRow.vue'

function makeRow(overrides: Partial<ArtistRow> = {}): ArtistRow {
  return {
    name: 'Rebecca Guay',
    printings: 120,
    illustrations: 80,
    first_year: 1995,
    last_year: 2024,
    top_artwork: {
      illustration_id: 'ill-1',
      name: 'Rancor',
      printings: 6,
      card_id: 'card-1',
      set_code: 'ulg',
      collector_number: '110',
      has_image: false,
    },
    tagged_artworks: 40,
    signature_tags: [
      {
        slug: 'fairy',
        label: 'Fairy',
        artworks: 9,
        share: 0.225,
        catalog_share: 0.02,
        lift: 11.25,
      },
    ],
    ...overrides,
  }
}

function mountRow(artist: ArtistRow, tagsLoaded = true) {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/:pathMatch(.*)*', component: { template: '<div />' } }],
  })
  return mount(ArtistLeaderboardRow, {
    props: { game: 'mtg', rank: 1, artist, minArtworks: 10, tagsLoaded },
    global: { plugins: [router] },
  })
}

function hrefOf(wrapper: ReturnType<typeof mountRow>, text: string): string {
  const link = wrapper.findAll('a').find((a) => a.text().startsWith(text))
  expect(link, `a link starting "${text}"`).toBeTruthy()
  return link!.attributes('href') ?? ''
}

const q = (href: string) => new URLSearchParams(href.slice(href.indexOf('?'))).get('q')

describe('ArtistLeaderboardRow', () => {
  it('links the artist, their most-printed artwork and their signature tags', () => {
    const wrapper = mountRow(makeRow())
    expect(q(hrefOf(wrapper, 'Rebecca Guay'))).toBe('a="Rebecca Guay"')
    expect(hrefOf(wrapper, 'Rancor')).toBe('/cards/mtg/cards/card-1')
    expect(q(hrefOf(wrapper, 'Fairy'))).toBe('art:fairy')
    expect(wrapper.text()).toContain('1995–2024')
    expect(wrapper.text()).toContain('11×')
  })

  it('titles the artist link as a search of that artist\u2019s credits', () => {
    const wrapper = mountRow(makeRow())
    const link = wrapper.findAll('a').find((a) => a.text().startsWith('Rebecca Guay'))
    expect(link?.attributes('title')).toBe('Search the cards Rebecca Guay is credited on')
  })

  it('shows "Most printed" only for an artwork printed more than once, in the singular', () => {
    const many = mountRow(makeRow())
    expect(many.text()).toContain('Most printed:')
    expect(many.text()).toContain('120 printings')
    expect(many.text()).toContain('80 artworks')
    const once = mountRow(
      makeRow({
        printings: 1,
        illustrations: 1,
        top_artwork: { ...makeRow().top_artwork!, printings: 1 },
      }),
    )
    expect(once.text()).not.toContain('Most printed')
    expect(once.text()).toContain('1 printing')
    expect(once.text()).not.toContain('1 printings')
    expect(once.text()).toContain('1 artwork')
    expect(once.text()).not.toContain('1 artworks')
    // The thumbnail still links the artwork.
    expect(once.findAll('a').some((a) => a.attributes('href') === '/cards/mtg/cards/card-1')).toBe(
      true,
    )
  })

  it('says when there is too little tagged work, or nothing stands out', () => {
    const few = mountRow(makeRow({ tagged_artworks: 3, signature_tags: null }))
    expect(few.text()).toContain('Too few tagged artworks (3 of the 10 needed)')
    const none = mountRow(makeRow({ signature_tags: [] }))
    expect(none.text()).toContain('No art tag stands out.')
  })

  it('shows no tag line at all when the art tags are not loaded', () => {
    const wrapper = mountRow(makeRow({ tagged_artworks: null, signature_tags: null }), false)
    expect(wrapper.text()).not.toContain('tagged')
    expect(wrapper.text()).not.toContain('stands out')
  })

  it('shows a plain placeholder, not the clipped card name, when the artwork has no image', () => {
    const wrapper = mountRow(makeRow())
    const thumb = wrapper.find('a[title="Rancor"]')
    expect(thumb.attributes('href')).toBe('/cards/mtg/cards/card-1')
    expect(thumb.attributes('aria-label')).toBe('Rancor')
    expect(thumb.find('[data-testid="thumb-placeholder"]').exists()).toBe(true)
    expect(thumb.text()).toBe('')
    expect(thumb.find('img').exists()).toBe(false)
  })

  it('shows the image when the artwork has one', () => {
    const wrapper = mountRow(
      makeRow({ top_artwork: { ...makeRow().top_artwork!, has_image: true } }),
    )
    const thumb = wrapper.find('a[title="Rancor"]')
    expect(thumb.find('img').exists()).toBe(true)
    expect(thumb.find('[data-testid="thumb-placeholder"]').exists()).toBe(false)
  })
})
