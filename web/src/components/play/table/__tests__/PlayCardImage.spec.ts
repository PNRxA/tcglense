import { describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import PlayCard from '../PlayCard.vue'
import type { PlayCardDef, PlayCardView } from '@/lib/api/play'

// The hover preview loads its `large` printing progressively over the `small` the table already
// drew (`PlayCardImage`); every other surface keeps one plain `<img>`. The trap worth pinning is
// the card swap: a reused `<img>` keeps painting the previous card until the new one decodes.

function def(cardId: string, extra: Partial<PlayCardDef> = {}): PlayCardDef {
  return {
    card_id: cardId,
    game: 'mtg',
    has_image: true,
    back_image: false,
    faces: [{ name: `Card ${cardId}` }],
    ...extra,
  } as PlayCardDef
}

function card(d: PlayCardDef, extra: Partial<PlayCardView> = {}): PlayCardView {
  return {
    id: 1,
    def: d,
    owner: 1,
    controller: 1,
    zone: 'battlefield',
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
    ...extra,
  }
}

function preview(c: PlayCardView) {
  return mount(PlayCard, {
    props: { card: c, game: 'mtg', size: 'large', placeholderSize: 'small', interactive: false },
  })
}

const main = '[data-play-image-main]'
const thumb = '[data-play-image-placeholder]'
const skeleton = '[data-play-image-skeleton]'

describe('PlayCard progressive image (the preview)', () => {
  it('renders the small placeholder under the large image, not lazy', () => {
    const w = preview(card(def('a')))
    expect(w.find(thumb).attributes('src')).toContain('/cards/a/image?size=small')
    expect(w.find(main).attributes('src')).toContain('/cards/a/image?size=large')
    expect(w.find(main).attributes('loading')).toBeUndefined()
    expect(w.findAll('img')).toHaveLength(2)
  })

  it('keeps the large image hidden until it loads, the skeleton until something does', async () => {
    const w = preview(card(def('a')))
    expect(w.find(main).classes()).toContain('opacity-0')
    expect(w.find(skeleton).exists()).toBe(true)

    await w.find(thumb).trigger('load')
    expect(w.find(skeleton).exists()).toBe(false)
    expect(w.find(thumb).classes()).toContain('blur-[2px]')
    expect(w.find(main).classes()).toContain('opacity-0')

    await w.find(main).trigger('load')
    expect(w.find(main).classes()).toContain('opacity-100')
    expect(w.find(main).classes()).toContain('transition-opacity')
  })

  it('shows a large image that was already cached at mount without a fade', async () => {
    const proto = HTMLImageElement.prototype
    const complete = Object.getOwnPropertyDescriptor(proto, 'complete')
    const natural = Object.getOwnPropertyDescriptor(proto, 'naturalWidth')
    Object.defineProperty(proto, 'complete', { configurable: true, get: () => true })
    Object.defineProperty(proto, 'naturalWidth', { configurable: true, get: () => 672 })
    try {
      const w = preview(card(def('a')))
      await w.vm.$nextTick()
      expect(w.find(main).classes()).toContain('opacity-100')
      expect(w.find(main).classes()).not.toContain('transition-opacity')
      expect(w.find(skeleton).exists()).toBe(false)
    } finally {
      if (complete) Object.defineProperty(proto, 'complete', complete)
      else delete (proto as { complete?: boolean }).complete
      if (natural) Object.defineProperty(proto, 'naturalWidth', natural)
      else delete (proto as { naturalWidth?: number }).naturalWidth
    }
  })

  it('resets on a card swap: new elements, not loaded, no trace of the old src', async () => {
    const w = preview(card(def('a')))
    await w.find(thumb).trigger('load')
    await w.find(main).trigger('load')
    const oldMain = w.find(main).element

    await w.setProps({ card: card(def('b')) })
    expect(w.find(main).element).not.toBe(oldMain)
    expect(w.find(main).classes()).toContain('opacity-0')
    expect(w.find(skeleton).exists()).toBe(true)
    for (const img of w.findAll('img')) {
      expect(img.attributes('src')).toContain('/cards/b/')
      expect(img.attributes('src')).not.toContain('/cards/a/')
    }
  })

  it('also resets when the face turns', async () => {
    const d = def('a', { back_image: true })
    const w = preview(card(d))
    await w.find(main).trigger('load')
    await w.setProps({ card: card(d, { face_index: 1 }) })
    expect(w.find(main).classes()).toContain('opacity-0')
  })

  it('keeps the thumbnail, sharp, when the large image fails', async () => {
    const w = preview(card(def('a')))
    await w.find(thumb).trigger('load')
    await w.find(main).trigger('error')
    expect(w.find(main).exists()).toBe(false)
    expect(w.find(thumb).exists()).toBe(true)
    expect(w.find(thumb).classes()).not.toContain('blur-[2px]')
    expect(w.find(thumb).classes()).not.toContain('opacity-0')
  })

  it('falls back to the name when both renditions fail', async () => {
    const w = preview(card(def('a')))
    await w.find(thumb).trigger('error')
    expect(w.find(skeleton).exists()).toBe(true)
    await w.find(main).trigger('error')
    expect(w.findAll('img')).toHaveLength(0)
    expect(w.text()).toContain('Card a')
  })

  it('asks for face 1 on both renditions of a card with its own back image', () => {
    const w = preview(card(def('a', { back_image: true }), { face_index: 1 }))
    expect(w.find(thumb).attributes('src')).toContain('size=small&face=1')
    expect(w.find(main).attributes('src')).toContain('size=large&face=1')
  })
})

describe('PlayCard on the table (no placeholder)', () => {
  it('renders exactly one plain lazy img, as before', () => {
    const w = mount(PlayCard, { props: { card: card(def('a')), game: 'mtg', size: 'small' } })
    const imgs = w.findAll('img')
    expect(imgs).toHaveLength(1)
    expect(imgs[0]!.attributes('src')).toContain('/cards/a/image?size=small')
    expect(imgs[0]!.attributes('loading')).toBe('lazy')
    expect(w.find(main).exists()).toBe(false)
    expect(w.find(skeleton).exists()).toBe(false)
  })

  it('leaves backs and text cards alone in the preview path too', () => {
    const back = preview(card(def('a'), { face_down: true }))
    expect(back.findAll('img')).toHaveLength(0)
    const text = preview(card(def('a', { has_image: false })))
    expect(text.findAll('img')).toHaveLength(0)
    expect(text.text()).toContain('Card a')
  })
})
