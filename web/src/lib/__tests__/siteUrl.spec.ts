import { afterEach, describe, expect, it, vi } from 'vitest'
import { computed } from 'vue'
import { getConfig } from '@/lib/api'
import { absoluteUrl, setPublicSiteUrl, siteOrigin } from '../siteUrl'

afterEach(() => {
  setPublicSiteUrl(null)
  vi.unstubAllGlobals()
})

describe('siteOrigin', () => {
  it('is the page origin until a public URL is configured', () => {
    expect(siteOrigin()).toBe(window.location.origin)
    // An older API without the field, and an empty value, are both "not configured".
    setPublicSiteUrl(undefined)
    expect(siteOrigin()).toBe(window.location.origin)
    setPublicSiteUrl('')
    expect(siteOrigin()).toBe(window.location.origin)
  })

  it('is the configured URL, without a trailing slash', () => {
    setPublicSiteUrl('https://cards.example/')
    expect(siteOrigin()).toBe('https://cards.example')
  })

  it('updates a link that was built before the config answered', () => {
    const link = computed(() => `${siteOrigin()}/u/alice-0001/mtg`)
    expect(link.value).toBe(`${window.location.origin}/u/alice-0001/mtg`)
    setPublicSiteUrl('https://cards.example')
    expect(link.value).toBe('https://cards.example/u/alice-0001/mtg')
  })

  it('is fed by reading the public config', async () => {
    const answer = (body: unknown) =>
      vi.fn<() => Promise<Response>>(() => Promise.resolve(Response.json(body)))
    vi.stubGlobal('fetch', answer({ public_site_url: 'https://cards.example' }))
    await getConfig()
    expect(siteOrigin()).toBe('https://cards.example')

    vi.stubGlobal('fetch', answer({ public_site_url: null }))
    await getConfig()
    expect(siteOrigin()).toBe(window.location.origin)
  })
})

describe('absoluteUrl', () => {
  it('passes through absolute URLs and makes paths absolute', () => {
    expect(absoluteUrl('https://cdn.example.com/x.png')).toBe('https://cdn.example.com/x.png')
    expect(absoluteUrl('/cards/mtg')).toBe(`${window.location.origin}/cards/mtg`)
    expect(absoluteUrl('cards/mtg')).toBe(`${window.location.origin}/cards/mtg`)
    expect(absoluteUrl(undefined)).toBeUndefined()
    expect(absoluteUrl('')).toBeUndefined()
  })

  it('resolves paths against the configured site', () => {
    setPublicSiteUrl('https://cards.example')
    expect(absoluteUrl('/cards/mtg')).toBe('https://cards.example/cards/mtg')
  })
})
