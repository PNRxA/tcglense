import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { defineComponent, h, nextTick } from 'vue'
import { mount } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import PlayCardPreview from '../PlayCardPreview.vue'
import { usePlayTable, type PlayTableApi } from '@/composables/usePlayTable'
import type { PlayCardView } from '@/lib/api/play'

// `PlayCardImage.spec.ts` pins the progressive image by mounting `PlayCard` with
// `placeholderSize` itself; this pins that the hover preview actually opts in. Drop the
// attribute and the preview silently falls back to a bare large `<img>` — an empty frame on
// the first hover, a broken-image icon on failure — with every other spec still green.

function card(): PlayCardView {
  return {
    id: 7,
    def: {
      card_id: 'a',
      game: 'mtg',
      has_image: true,
      back_image: false,
      faces: [{ name: 'Card a' }],
    } as PlayCardView['def'],
    owner: 1,
    controller: 1,
    // A peek's library card: the store never holds one, so the preview keeps it open without
    // a seeded snapshot (a battlefield card missing from the store closes it at once).
    zone: 'library',
    tapped: false,
    face_down: false,
    face_index: 0,
    revealed: false,
    shown_to: [],
    counters: {},
    commander_casts: 0,
    x: 0.5,
    y: 0.5,
    attached_to: null,
    power_toughness: null,
    visible_to: null,
  }
}

const mounted: Array<{ unmount: () => void }> = []

// The real table engine, provided the way `PlayTable` provides it.
function mountPreview(): PlayTableApi {
  let api!: PlayTableApi
  const Host = defineComponent({
    setup() {
      api = usePlayTable()
      return () => h(PlayCardPreview)
    },
  })
  mounted.push(mount(Host))
  return api
}

beforeEach(() => {
  setActivePinia(createPinia())
})

afterEach(() => {
  while (mounted.length) mounted.pop()?.unmount()
  document.body.innerHTML = ''
})

describe('PlayCardPreview', () => {
  it('loads the large image over the small one the table already drew', async () => {
    const api = mountPreview()
    api.preview.value = {
      card: card(),
      anchor: { left: 10, top: 10, width: 80, height: 112 },
      pinned: false,
    }
    await nextTick()
    // It teleports to the body, so the wrapper itself holds none of it.
    const preview = document.body.querySelector('[data-play-preview]')
    expect(preview).not.toBeNull()
    const thumb = preview!.querySelector('[data-play-image-placeholder]')
    const main = preview!.querySelector('[data-play-image-main]')
    expect(thumb, 'the preview opts into the progressive image').not.toBeNull()
    expect(main).not.toBeNull()
    expect(thumb?.getAttribute('src')).toContain('/cards/a/image?size=small')
    expect(main?.getAttribute('src')).toContain('/cards/a/image?size=large')
  })

  it('tells the mobile app’s back button whether it covers the screen', async () => {
    const api = mountPreview()
    const preview = { card: card(), anchor: { left: 10, top: 10, width: 80, height: 112 } }
    api.preview.value = { ...preview, pinned: false }
    await nextTick()
    expect(document.body.querySelector('[data-play-preview="pinned"]')).toBeNull()
    api.preview.value = { ...preview, pinned: true }
    await nextTick()
    expect(document.body.querySelector('[data-play-preview="pinned"]')).not.toBeNull()
  })

  it('renders nothing without a preview', async () => {
    mountPreview()
    await nextTick()
    expect(document.body.querySelector('[data-play-preview]')).toBeNull()
  })
})
