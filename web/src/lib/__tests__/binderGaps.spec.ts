import { afterEach, describe, expect, it, vi } from 'vitest'
import { addBinderGapsToWishlist, getBinderGapsBuyList } from '../api'

// The binder's "gaps to buy" endpoints: the shopping list is an authed GET, the wish-list add
// an authed POST with no body.

describe('binder gap endpoints', () => {
  afterEach(() => vi.unstubAllGlobals())

  function stubFetch() {
    type Init = { method?: string; headers: Record<string, string>; body?: string }
    const fetchMock = vi.fn<(url: string, init: Init) => Promise<Response>>(
      async () => ({ ok: true, status: 200, text: async () => '{}' }) as Response,
    )
    vi.stubGlobal('fetch', fetchMock)
    return fetchMock
  }

  it('reads the gaps’ buy list', async () => {
    const fetchMock = stubFetch()
    await getBinderGapsBuyList('tok', 'mtg', 7)
    const [url, init] = fetchMock.mock.calls[0]!
    expect(url).toContain('/api/binders/mtg/7/reservations/buy-list')
    expect(init.method ?? 'GET').toBe('GET')
    expect(init.headers.Authorization).toBe('Bearer tok')
  })

  it('POSTs the wish-list add with no body', async () => {
    const fetchMock = stubFetch()
    await addBinderGapsToWishlist('tok', 'mtg', 7)
    const [url, init] = fetchMock.mock.calls[0]!
    expect(url).toContain('/api/binders/mtg/7/reservations/wishlist')
    expect(init.method).toBe('POST')
    expect(init.body).toBeUndefined()
    expect(init.headers.Authorization).toBe('Bearer tok')
  })
})
