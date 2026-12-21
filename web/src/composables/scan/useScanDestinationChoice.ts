import { computed, ref, watch, type Ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { useBindersQuery } from '@/composables/binderQueries'
import { useDecksQuery } from '@/composables/useDecks'
import {
  formatScanDestination,
  parseScanDestination,
  type ScanDestinationKey,
} from '@/lib/scanDestination'
import { useScanPreferencesStore } from '@/stores/scanPreferences'

// The scan page's destination *choice*: where it starts (a `?to=` deep link wins, else the last
// destination remembered in the scan preferences), the binders and decks of the game to choose
// from, and whether the chosen binder/deck still exists. The session (`useScanSession`) owns
// *changing* it, because a change commits the tentative card first; this module only mirrors
// each change into the preference and the URL (so a reload or a shared link lands in the same
// place) and says when the key names something that is gone.

export function useScanDestinationChoice(game: Ref<string>) {
  const route = useRoute()
  const router = useRouter()
  const prefs = useScanPreferencesStore()

  const linked = route.query.to
  const key = ref<ScanDestinationKey>(
    linked !== undefined ? parseScanDestination(linked) : prefs.destination(),
  )

  const bindersQuery = useBindersQuery(game)
  const decksQuery = useDecksQuery(game)
  const binders = computed(() => bindersQuery.data.value?.data ?? [])
  const decks = computed(() => decksQuery.data.value?.data ?? [])

  /** The key names a binder/deck the loaded list doesn't have (deleted, another account's,
   * another game's) — the page falls back to the collection. Unknown until the list loads. */
  const invalid = computed(() => {
    const k = key.value
    if (k.kind === 'binder') {
      return bindersQuery.isSuccess.value && !binders.value.some((b) => b.id === k.binderId)
    }
    if (k.kind === 'deck') {
      return decksQuery.isSuccess.value && !decks.value.some((d) => d.id === k.deckId)
    }
    return false
  })

  watch(
    key,
    (next) => {
      if (invalid.value) return
      prefs.setDestination(next)
      const to = next.kind === 'collection' ? undefined : formatScanDestination(next)
      if (route.query.to === to) return
      const query = { ...route.query }
      if (to === undefined) delete query.to
      else query.to = to
      void router.replace({ query })
    },
    { deep: true },
  )

  return {
    key,
    binders,
    decks,
    invalid,
    loading: computed(() => bindersQuery.isPending.value || decksQuery.isPending.value),
  }
}
