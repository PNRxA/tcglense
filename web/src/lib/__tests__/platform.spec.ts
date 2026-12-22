import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { request, requestBlob } from '@/lib/api/client'
import { isNativeApp } from '@/lib/platform'
import { setFallbackSiteOrigin, setPublicSiteUrl, siteOrigin } from '@/lib/siteUrl'

const shell = (native: boolean) => vi.stubGlobal('Capacitor', { isNativePlatform: () => native })

afterEach(() => {
  vi.unstubAllEnvs()
  vi.unstubAllGlobals()
})

describe('isNativeApp', () => {
  it('needs both the app build and the native shell', () => {
    expect(isNativeApp()).toBe(false)
    // A page or an extension can't switch the website into app mode.
    shell(true)
    expect(isNativeApp()).toBe(false)
    vi.stubEnv('MODE', 'app')
    expect(isNativeApp()).toBe(true)
    shell(false)
    expect(isNativeApp()).toBe(false)
  })
})

describe('request credentials', () => {
  const fetchMock = vi.fn<typeof fetch>()
  beforeEach(() => {
    fetchMock.mockReset().mockImplementation(async () => new Response('{}'))
    vi.stubGlobal('fetch', fetchMock)
  })
  const modes = () => fetchMock.mock.calls.map(([, init]) => init?.credentials)

  it('includes the cookie on the website', async () => {
    await request('/api/x')
    await requestBlob('/api/x')
    await request('/api/x', { credentials: 'omit' })
    expect(modes()).toEqual(['include', 'include', 'omit'])
  })

  it('omits it from every request in the app', async () => {
    vi.stubEnv('MODE', 'app')
    shell(true)
    await request('/api/x')
    await requestBlob('/api/x')
    await request('/api/x', { credentials: 'include' })
    expect(modes()).toEqual(['omit', 'omit', 'omit'])
  })
})

it('the app’s links fall back to the site it was built for, never the page’s own origin', () => {
  setPublicSiteUrl(null)
  expect(siteOrigin()).toBe(window.location.origin)
  setFallbackSiteOrigin('https://built.example/')
  expect(siteOrigin()).toBe('https://built.example')
  setPublicSiteUrl('https://public.example')
  expect(siteOrigin()).toBe('https://public.example')
  setPublicSiteUrl(null)
  setFallbackSiteOrigin(null)
})
