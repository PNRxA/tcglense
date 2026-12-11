import { describe, expect, it, vi } from 'vitest'
import { defineComponent, h, ref } from 'vue'
import { flushPromises, mount } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import type { RuleEntry, RuleHit, RuleKind, RulesResponse } from '@/lib/api'

const api = vi.hoisted(() => ({
  getRules: vi.fn<typeof import('@/lib/api').getRules>(),
}))

vi.mock('@/lib/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/api')>()),
  ...api,
}))

import { childDepth, useRulesQuery } from '@/composables/useRules'

function entry(number: string, kind: RuleKind): RuleEntry {
  return { number, kind, text: '', heading: false, examples: [], child_count: 0 }
}

describe('childDepth', () => {
  it('sits a section’s rules and a rule’s subrules at the left edge', () => {
    expect(childDepth(entry('702', 'rule'), entry('7', 'section'))).toBe(0)
    expect(childDepth(entry('613.1', 'subrule'), entry('613', 'rule'))).toBe(0)
    expect(childDepth(entry('702.19a', 'sub_subrule'), entry('702.19', 'subrule'))).toBe(0)
  })

  it('indents a lettered subrule under its subrule on a rule’s page', () => {
    expect(childDepth(entry('613.1a', 'sub_subrule'), entry('613', 'rule'))).toBe(1)
  })
})

function hit(number: string): RuleHit {
  return { ...entry(number, 'subrule'), term: null, ancestors: [] }
}

function answer(query: string | null, numbers: string[], total = numbers.length): RulesResponse {
  return {
    effective_date: '2026-11-06',
    source: { name: 'CR', publisher: 'WotC', url: 'https://example.test' },
    sections: [],
    query,
    total,
    data: numbers.map(hit),
  }
}

function withSetup(q: string) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const committed = ref(q)
  let result!: ReturnType<typeof useRulesQuery>
  mount(
    defineComponent({
      setup() {
        result = useRulesQuery(ref('mtg'), committed)
        return () => h('div')
      },
    }),
    { global: { plugins: [[VueQueryPlugin, { queryClient: qc }]] } },
  )
  return { result, committed }
}

describe('useRulesQuery', () => {
  it("shows the hits even when the server's trim echoes a different query", async () => {
    // U+0085 survives JS `trim` but not Rust's `str::trim`, so the echo never equals the
    // query the page asked with — the hits are still this query's.
    api.getRules.mockResolvedValue(answer('layers', ['613.1', '613.2'], 26))
    const { result } = withSetup('layers\u0085')
    await flushPromises()
    expect(api.getRules).toHaveBeenCalledWith(
      'mtg',
      { q: 'layers\u0085', limit: 25 },
      expect.anything(),
    )
    expect(result.hits.value.map((h) => h.number)).toEqual(['613.1', '613.2'])
    expect(result.total.value).toBe(26)
  })

  it("never shows a previous query's hits while the next one loads", async () => {
    api.getRules.mockResolvedValueOnce(answer('layers', ['613.1']))
    const { result, committed } = withSetup('layers')
    await flushPromises()
    expect(result.hits.value).toHaveLength(1)

    let resolve!: (value: RulesResponse) => void
    api.getRules.mockReturnValueOnce(new Promise((r) => (resolve = r)))
    committed.value = 'trample'
    await flushPromises()
    expect(result.updating.value).toBe(true)
    expect(result.hits.value).toEqual([])
    expect(result.total.value).toBeNull()
    // The contents stay on screen meanwhile.
    expect(result.source.value?.name).toBe('CR')

    resolve(answer('trample', ['702.19a', '702.19b']))
    await flushPromises()
    expect(result.updating.value).toBe(false)
    expect(result.hits.value.map((h) => h.number)).toEqual(['702.19a', '702.19b'])
  })

  it('shows no hits for the contents-only call', async () => {
    api.getRules.mockResolvedValue(answer(null, []))
    const { result } = withSetup('   ')
    await flushPromises()
    expect(result.searching.value).toBe(false)
    expect(result.hits.value).toEqual([])
    expect(result.total.value).toBeNull()
  })
})
