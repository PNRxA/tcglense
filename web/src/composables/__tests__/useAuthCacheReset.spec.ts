import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { defineComponent } from 'vue'
import { flushPromises, mount } from '@vue/test-utils'
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query'
import { createPinia, setActivePinia } from 'pinia'
import { clearAuthedQueries, useAuthCacheReset } from '@/composables/useAuthCacheReset'
import { recallSeatToken, rememberSeatToken } from '@/lib/playSeat'
import { useAuthedQuery } from '@/lib/queries'
import { useAuthStore } from '@/stores/auth'
import type { User } from '@/lib/api'

const USER_A: User = {
  id: 1,
  email: 'a@x.test',
  created_at: '2026-01-01T00:00:00Z',
  username: null,
  discriminator: null,
  handle: null,
  currency: 'USD',
  accent: 'pink',
}
const USER_B: User = {
  id: 2,
  email: 'b@x.test',
  created_at: '2026-01-02T00:00:00Z',
  username: null,
  discriminator: null,
  handle: null,
  currency: 'AUD',
  accent: 'pink',
}

// Seed a per-user (authed) query and a public one so we can assert the reset drops only
// the former. fetchQuery attaches `meta` to the cached query exactly like useAuthedQuery.
async function seedCache(qc: QueryClient) {
  await qc.fetchQuery({
    queryKey: ['collection', 'mtg'],
    queryFn: () => 'private-collection',
    meta: { authed: true },
  })
  await qc.fetchQuery({ queryKey: ['games'], queryFn: () => 'public-games' })
}

const mounted: Array<ReturnType<typeof mount>> = []

describe('clearAuthedQueries', () => {
  it('removes only queries tagged meta.authed, leaving public catalog data', async () => {
    const qc = new QueryClient()
    await seedCache(qc)
    expect(qc.getQueryData(['collection', 'mtg'])).toBe('private-collection')

    clearAuthedQueries(qc)

    expect(qc.getQueryData(['collection', 'mtg'])).toBeUndefined()
    expect(qc.getQueryData(['games'])).toBe('public-games')
  })

  it('drops setQueryData-seeded per-user entries that carry no meta', () => {
    const qc = new QueryClient()
    // The per-card entry mutations write straight into the cache; in the quick-add flow no
    // entry-query observer is mounted, so this cache entry is built with meta === undefined
    // — it must still be dropped, matched by its key prefix rather than the meta tag.
    qc.setQueryData(['collection-entry', 'mtg', 'card-x'], { quantity: 1, foil_quantity: 0 })
    qc.setQueryData(['wishlist-entry', 'mtg', 'card-y'], { quantity: 2, foil_quantity: 0 })
    qc.setQueryData(['card', 'mtg', 'card-x'], 'public-card')
    expect(qc.getQueryState(['collection-entry', 'mtg', 'card-x'])?.data).toBeDefined()

    clearAuthedQueries(qc)

    expect(qc.getQueryData(['collection-entry', 'mtg', 'card-x'])).toBeUndefined()
    expect(qc.getQueryData(['wishlist-entry', 'mtg', 'card-y'])).toBeUndefined()
    // A public key that isn't per-user must survive.
    expect(qc.getQueryData(['card', 'mtg', 'card-x'])).toBe('public-card')
  })

  it('drops the play family, whose room list is scoped to the signed-in player', () => {
    const qc = new QueryClient()
    qc.setQueryData(['play-rooms', 'mtg'], { data: [] })
    qc.setQueryData(['play-room', 'mtg', 'ABC234'], { code: 'ABC234' })

    clearAuthedQueries(qc)

    // Rooms you host or hold a seat in are per-identity; leaving them cached would show the
    // previous account's tables to the next signed-in user (issue #177's shape).
    expect(qc.getQueryData(['play-rooms', 'mtg'])).toBeUndefined()
    expect(qc.getQueryData(['play-room', 'mtg', 'ABC234'])).toBeUndefined()
  })
})

describe('useAuthCacheReset', () => {
  let qc: QueryClient
  let auth: ReturnType<typeof useAuthStore>
  let reset: ReturnType<typeof useAuthCacheReset>

  beforeEach(() => {
    setActivePinia(createPinia())
    localStorage.clear()
    auth = useAuthStore()
    qc = new QueryClient()
    const host = defineComponent({
      setup() {
        reset = useAuthCacheReset()
        return () => null
      },
    })
    mounted.push(mount(host, { global: { plugins: [[VueQueryPlugin, { queryClient: qc }]] } }))
  })

  afterEach(() => {
    mounted.forEach((wrapper) => wrapper.unmount())
    mounted.length = 0
  })

  it('drops per-user data on logout (user → null)', async () => {
    auth.user = USER_A
    await flushPromises()
    await seedCache(qc)

    auth.user = null
    await flushPromises()

    expect(qc.getQueryData(['collection', 'mtg'])).toBeUndefined()
    expect(qc.getQueryData(['games'])).toBe('public-games')
  })

  it('drops the previous account on an account switch (A → B)', async () => {
    auth.user = USER_A
    await flushPromises()
    await seedCache(qc)
    expect(qc.getQueryData(['collection', 'mtg'])).toBe('private-collection')

    auth.user = USER_B
    await flushPromises()

    expect(qc.getQueryData(['collection', 'mtg'])).toBeUndefined()
    expect(qc.getQueryData(['games'])).toBe('public-games')
  })

  it('does not clear on a token-only refresh (same user id)', async () => {
    auth.user = USER_A
    await flushPromises()
    await seedCache(qc)

    // A silent refresh rotates the access token but keeps the same identity; a new user
    // object with the same id must not wipe the cache.
    auth.accessToken = 'rotated-token'
    auth.user = { ...USER_A }
    await flushPromises()

    expect(qc.getQueryData(['collection', 'mtg'])).toBe('private-collection')
  })

  it('changes the account key only when one account replaces another', async () => {
    const steps: Array<[User | null, number]> = [
      [USER_A, 0], // boot restore
      [{ ...USER_A }, 0], // token refresh of the same account
      [USER_B, 1], // another tab signed in as someone else
      [null, 1], // logout
      [USER_A, 1], // login
    ]
    for (const [user, expected] of steps) {
      auth.user = user
      await flushPromises()
      expect(reset.accountKey.value).toBe(expected)
    }
  })

  it("forgets the play table's seat tokens on an identity change", async () => {
    auth.user = USER_A
    await flushPromises()
    rememberSeatToken('mtg', 'ABC234', 'ada-seat-token')

    auth.user = USER_B
    await flushPromises()

    // A seat token is proof of a seat, not of a session: it lives in localStorage and would
    // outlive the account that earned it, seating the next user in Ada's chair the moment
    // they opened that room's link.
    expect(recallSeatToken('mtg', 'ABC234')).toBeNull()
  })

  it('keeps a seat token across the boot transition (null → id)', async () => {
    // The same null→id flip that must not wipe the query cache must not evict a seat either:
    // a guest who took a seat and *then* signed in is the same person at the same table.
    rememberSeatToken('mtg', 'ABC234', 'guest-seat-token')

    auth.user = USER_A
    await flushPromises()

    expect(recallSeatToken('mtg', 'ABC234')).toBe('guest-seat-token')
  })

  it('keeps per-user queries fired before the user id lands (null → id boot)', async () => {
    // Under the non-blocking guard, refresh sets the token and authed queries start
    // BEFORE fetchMe resolves the user id. The subsequent null→id flip must NOT wipe
    // those caches (it used to double-fetch every per-user query on every boot).
    auth.accessToken = 'boot-token'
    await seedCache(qc)
    expect(qc.getQueryData(['collection', 'mtg'])).toBe('private-collection')

    auth.user = USER_A // null → id: fetchMe lands
    await flushPromises()

    expect(qc.getQueryData(['collection', 'mtg'])).toBe('private-collection')
  })
})

// The reset only works because `useAuthedQuery` tags every per-user read with
// `meta.authed` — the load-bearing half of the #177 fix. The tests above hand-stamp that
// meta, so they'd stay green if the wrapper stopped tagging. This drives the *real*
// wrapper end-to-end so a regression of the tag (a rename/removal) fails the suite.
describe('useAuthedQuery tags its cached query so clearAuthedQueries catches it', () => {
  it('a real authed query is tagged meta.authed and dropped by the reset', async () => {
    const pinia = createPinia()
    setActivePinia(pinia)
    // Signed in, so `useAuthedQuery`'s `enabled` gate opens and it actually fetches.
    useAuthStore().accessToken = 'test-token'
    const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } })

    // Built as an intermediate variable (not an inline literal) to sidestep the
    // excess-property check the useAuthed* wrappers trip on — see useCollection.ts.
    const options = {
      queryKey: ['collection', 'mtg'],
      queryFn: (_token: string) => Promise.resolve('private-collection'),
    }
    const host = defineComponent({
      setup: () => useAuthedQuery<string>(options),
      render: () => null,
    })
    mounted.push(
      mount(host, { global: { plugins: [pinia, [VueQueryPlugin, { queryClient: qc }]] } }),
    )

    await flushPromises()
    expect(qc.getQueryData(['collection', 'mtg'])).toBe('private-collection')

    clearAuthedQueries(qc)
    expect(qc.getQueryData(['collection', 'mtg'])).toBeUndefined()
  })
})
