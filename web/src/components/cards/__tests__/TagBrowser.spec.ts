import { describe, it, expect, afterEach, vi } from 'vitest'

import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import type { TagEntry, TagKind } from '@/lib/api'
import TagBrowser from '../TagBrowser.vue'

// Only used by the still-loading case below; every other test primes the query cache, so the
// fetcher is never reached.
const getTags = vi.hoisted(() => vi.fn<(...args: unknown[]) => Promise<{ data: TagEntry[] }>>())
vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  getTags,
}))

function tag(slug: string, count = 1): TagEntry {
  return { slug, label: slug, count, description: null }
}

let wrapper: VueWrapper | undefined

// The dialog content is teleported to <body>, which persists across tests — unmount so one
// case's markup can't be read as the next one's.
afterEach(() => {
  wrapper?.unmount()
  wrapper = undefined
})

/** Mount the (open) browser with `tags` already in the cache — no network in tests. */
async function mountBrowser(kind: TagKind, tags: TagEntry[], modelValue = '') {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  queryClient.setQueryData(['tags-all', kind, 'mtg'], { data: tags })
  wrapper = mount(TagBrowser, {
    props: { game: 'mtg', kind, modelValue, open: true },
    global: { plugins: [[VueQueryPlugin, { queryClient }]] },
  })
  await flushPromises()
  return wrapper
}

/** Text of the teleported dialog. */
function dialogText(): string {
  return document.body.textContent ?? ''
}

function dialogButton(label: string): HTMLElement | undefined {
  return [...document.body.querySelectorAll('button')].find((b) => b.textContent?.includes(label))
}

describe.each([
  { kind: 'art' as const, title: 'Browse art tags', noun: 'art tag', key: 'art' },
  { kind: 'oracle' as const, title: 'Browse function tags', noun: 'function tag', key: 'otag' },
])('TagBrowser ($kind)', ({ kind, title, noun, key }) => {
  it('titles the dialog for its vocabulary and names its filter key', async () => {
    await mountBrowser(kind, [tag('squirrel')])
    expect(dialogText()).toContain(title)
    expect(dialogText()).toContain(`${key}:`)
  })

  it('lists the vocabulary with each tag count', async () => {
    await mountBrowser(kind, [tag('bear', 12), tag('squirrel', 228)])
    expect(dialogText()).toContain('squirrel')
    expect(dialogText()).toContain('228')
    expect(dialogText()).toContain('bear')
  })

  it('reports an unimported vocabulary as such, not as an unmatched filter', async () => {
    // The server returns an empty list until the tag dataset has been imported; the
    // filter box is untouched here, so blaming a search term would send the reader hunting
    // for a typo they never made.
    await mountBrowser(kind, [])
    expect(dialogText()).toContain(`No ${noun}s have been imported yet`)
    expect(dialogText()).not.toContain('No tags match')
  })

  it('blames the filter only when a filter actually excluded everything', async () => {
    await mountBrowser(kind, [tag('squirrel')])
    const filter = document.body.querySelector<HTMLInputElement>(
      `input[aria-label="Filter ${noun}s"]`,
    )
    expect(filter).toBeTruthy()
    filter!.value = 'dragon'
    filter!.dispatchEvent(new Event('input'))
    await flushPromises()

    expect(dialogText()).toContain('No tags match "dragon"')
    expect(dialogText()).not.toContain(`No ${noun}s have been imported yet`)
  })

  it('says it is loading while the vocabulary is still in flight', async () => {
    // Pins the arm *order*: an unresolved fetch has no tags either, so an
    // empty-vocabulary check placed above the pending one would claim nothing was ever
    // imported while the request is still running.
    getTags.mockReturnValue(new Promise(() => {}))
    const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    wrapper = mount(TagBrowser, {
      props: { game: 'mtg', kind, modelValue: '', open: true },
      global: { plugins: [[VueQueryPlugin, { queryClient }]] },
    })
    await flushPromises()

    expect(dialogText()).toContain('Loading tags…')
    expect(dialogText()).not.toContain(`No ${noun}s have been imported yet`)
    expect(getTags).toHaveBeenCalledWith(kind, 'mtg')
  })

  it(`toggles a clicked tag into the shared query as a \`${key}:\` token`, async () => {
    const browser = await mountBrowser(kind, [tag('squirrel')])
    dialogButton('squirrel')?.click()
    await flushPromises()
    expect(browser.emitted('update:modelValue')?.slice(-1)[0]).toEqual([`${key}:squirrel`])
  })

  it("marks only its own vocabulary's tags as selected", async () => {
    // `art:ramp` is an art filter; the function-tag browser must not tick `ramp` for it
    // (and vice versa) — the same slug in the other vocabulary is a different filter.
    const other = key === 'art' ? 'otag' : 'art'
    await mountBrowser(kind, [tag('ramp'), tag('squirrel')], `${other}:ramp ${key}:squirrel`)
    expect(dialogButton('ramp')?.getAttribute('aria-pressed')).toBe('false')
    expect(dialogButton('squirrel')?.getAttribute('aria-pressed')).toBe('true')
  })
})
