import { computed, ref, watch, type Ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { useDecksQuery, useFoldersQuery } from '@/composables/useDecks'
import { parseSharedScope, sharedScopeQuery } from '@/lib/sharedCards'
import type { SharedCardsScope } from '@/lib/api'

/** The picker's value for every deck, and for a hand-picked list. A folder is `folder:<id>`. */
export const SCOPE_ALL = 'all'
export const SCOPE_DECKS = 'decks'

// The shared-cards page's scope (issue #762): every deck (the default), one folder, or decks
// picked by hand — "can I bring these three to game night without proxies?". The scope rides
// the URL (`?folder=` / `?decks=`, `lib/sharedCards.ts`), so a scope is a link and Back undoes
// a change: switching between kinds *pushes* an entry, ticking decks on and off within a pick
// *replaces* it, the DeckCompare idiom.
//
// One state lives outside the URL: "Choose decks" picked with nothing ticked yet. That is not
// a scope the API can answer (an empty list is a 422, and every deck is a different question),
// so the read waits (`awaitingPick`) rather than showing the all-decks answer under a picker
// that says otherwise. It rides the all-decks URL: picked from a folder, it *pushes* that URL
// (so the picker, the chips and the held read agree, and Back returns to the folder), and the
// first tick then *replaces* that entry. Any other change of scope — a pick, a link,
// Back/Forward — ends it; only this composable's own navigations into it keep it.
export function useSharedScope(game: Ref<string>) {
  const route = useRoute()
  const router = useRouter()

  const scope = computed<SharedCardsScope>(() => parseSharedScope(route.query))
  const choosing = ref(false)
  // Set across a navigation this composable makes *into* the choosing state, so the watch
  // below keeps it; every other scope change (a link, Back/Forward) ends the pick.
  let keepChoosing = false
  // Whether the current history entry was pushed only to hold the choosing state (picked
  // from a folder): the first tick replaces it rather than stacking an all-decks entry.
  let choosingEntry = false
  // `sync`, so it runs inside the navigation it reacts to, before `keepChoosing` is cleared.
  watch(
    scope,
    () => {
      if (!keepChoosing) {
        choosing.value = false
        choosingEntry = false
      }
    },
    { flush: 'sync' },
  )

  const foldersQuery = useFoldersQuery(game)
  const folders = computed(() => foldersQuery.data.value?.data ?? [])
  const decksQuery = useDecksQuery(game)
  const decks = computed(() => decksQuery.data.value?.data ?? [])

  function go(next: SharedCardsScope, replace: boolean, choose = false) {
    const to = { query: sharedScopeQuery(next) }
    keepChoosing = choose
    void (replace ? router.replace(to) : router.push(to)).finally(() => {
      keepChoosing = false
    })
  }

  /** The picker's string model: `all`, `folder:<id>` or `decks`. */
  const selection = computed({
    get: () => {
      const s = scope.value
      if (s.kind === 'folder') return `folder:${s.id}`
      if (s.kind === 'decks' || choosing.value) return SCOPE_DECKS
      return SCOPE_ALL
    },
    set: (value: string) => {
      if (value === SCOPE_DECKS) {
        if (scope.value.kind === 'decks') return
        choosing.value = true
        // From a folder: leave it, or the picker would still read "Folder: …" with no chips
        // while the read waits for a pick.
        if (scope.value.kind === 'folder') {
          choosingEntry = true
          go({ kind: 'all' }, false, true)
        }
        return
      }
      choosing.value = false
      choosingEntry = false
      const folder = /^folder:(\d+)$/.exec(value)
      go(folder ? { kind: 'folder', id: Number(folder[1]) } : { kind: 'all' }, false)
    },
  })

  const pickedIds = computed(() => (scope.value.kind === 'decks' ? scope.value.ids : []))
  const picking = computed(() => selection.value === SCOPE_DECKS)
  const awaitingPick = computed(() => choosing.value && scope.value.kind !== 'decks')

  /** Tick a deck in or out of the hand-picked scope. Unticking the last keeps the picker on
   * "Choose decks", waiting for a pick. */
  function toggleDeck(id: number) {
    const current = pickedIds.value
    const ids = current.includes(id) ? current.filter((d) => d !== id) : [...current, id]
    if (ids.length === 0) {
      choosing.value = true
      go({ kind: 'all' }, true, true)
      return
    }
    // The first tick starts a new scope (push) — unless the choosing state has its own entry,
    // which it then takes over; later ticks refine it (replace).
    go({ kind: 'decks', ids }, current.length > 0 || choosingEntry)
  }

  return {
    scope,
    selection,
    folders,
    decks,
    pickedIds,
    picking,
    awaitingPick,
    toggleDeck,
  }
}
