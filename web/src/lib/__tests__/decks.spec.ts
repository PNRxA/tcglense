import { afterEach, describe, expect, it, vi } from 'vitest'

import {
  ApiError,
  deckExportPath,
  exportDeckFile,
  getNeededBuyList,
  getNeededCards,
  getSharedCards,
  importDeck,
  type DeckImportRequest,
} from '../api'

describe('deck import/export API', () => {
  afterEach(() => vi.unstubAllGlobals())

  it('POSTs a provider deck upload as the unified import body', async () => {
    type FetchInit = { method: string; headers: Record<string, string>; body: string }
    const fetchMock = vi.fn<(url: string, init: FetchInit) => Promise<Response>>(
      async () =>
        ({
          ok: true,
          status: 200,
          text: async () => JSON.stringify({ provider: 'archidekt', matched_cards: 2 }),
        }) as Response,
    )
    vi.stubGlobal('fetch', fetchMock)
    const body: DeckImportRequest = {
      provider: 'archidekt',
      source: null,
      contents: 'Quantity,Scryfall ID,Categories\n1,abc,Mainboard\n',
      format: 'csv',
      name: 'Imported',
      auto_categorize: true,
    }

    await importDeck('tok', 'mtg', body)

    const [url, init] = fetchMock.mock.calls[0]!
    expect(url).toContain('/api/decks/mtg/import')
    expect(init.method).toBe('POST')
    expect(init.headers.Authorization).toBe('Bearer tok')
    expect(JSON.parse(init.body)).toEqual(body)
  })

  it('builds an encoded deck export path', () => {
    expect(deckExportPath('a/b', 42, 'moxfield-text')).toBe(
      '/api/decks/a%2Fb/42/export?format=moxfield-text',
    )
  })

  it('downloads a deck export with bearer auth and surfaces failures', async () => {
    const csv = new Blob(['Count,Name\n1,Card\n'], { type: 'text/csv' })
    type FetchInit = { headers: Record<string, string> }
    const fetchMock = vi.fn<(url: string, init: FetchInit) => Promise<Response>>(
      async () => ({ ok: true, status: 200, blob: async () => csv }) as Response,
    )
    vi.stubGlobal('fetch', fetchMock)

    await expect(exportDeckFile('tok', 'mtg', 42, 'moxfield')).resolves.toBe(csv)
    expect(fetchMock.mock.calls[0]![0]).toContain('/api/decks/mtg/42/export?format=moxfield')
    expect(fetchMock.mock.calls[0]![1].headers.Authorization).toBe('Bearer tok')

    fetchMock.mockResolvedValueOnce({ ok: false, status: 404 } as Response)
    await expect(exportDeckFile('tok', 'mtg', 42, 'archidekt')).rejects.toBeInstanceOf(ApiError)
  })
})

describe('needed + shared-cards reads (issue #762)', () => {
  afterEach(() => vi.unstubAllGlobals())

  function stubFetch() {
    const fetchMock = vi.fn<(url: string) => Promise<Response>>(
      async () => ({ ok: true, status: 200, text: async () => '{}' }) as Response,
    )
    vi.stubGlobal('fetch', fetchMock)
    return () => fetchMock.mock.calls.map(([url]) => url)
  }

  it('asks the list and its buy list the same question, demand included', async () => {
    const urls = stubFetch()
    await getNeededCards('tok', 'mtg', 'card', 7, 'max')
    await getNeededBuyList('tok', 'mtg', 'card', 7, 'max')
    await getNeededCards('tok', 'mtg')
    const [list, buy, plain] = urls()
    expect(list).toContain('/api/decks/mtg/needed?mode=card&demand=max&deck_id=7')
    expect(buy).toContain('/api/decks/mtg/needed/buy-list?mode=card&demand=max&deck_id=7')
    expect(plain).toContain('/api/decks/mtg/needed?mode=card&demand=sum')
  })

  it('names the shared-cards scope as deck_ids, folder_id, or nothing', async () => {
    const urls = stubFetch()
    await getSharedCards('tok', 'mtg')
    await getSharedCards('tok', 'mtg', { kind: 'decks', ids: [1, 2, 3] })
    await getSharedCards('tok', 'mtg', { kind: 'folder', id: 4 })
    const [all, decks, folder] = urls()
    expect(all!.endsWith('/api/decks/mtg/shared-cards')).toBe(true)
    expect(decks).toContain('/api/decks/mtg/shared-cards?deck_ids=1%2C2%2C3')
    expect(folder).toContain('/api/decks/mtg/shared-cards?folder_id=4')
  })
})
