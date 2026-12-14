import { computed, ref, toValue, type ComputedRef, type MaybeRefOrGetter, type Ref } from 'vue'
import type { PlaySelection } from '@/composables/usePlaySelection'
import { confirmText, zoneVerbsFor, type PlayZoneVerb } from '@/lib/playBatch'

/** A whole-zone verb as a menu offers it: its words and how many cards it would move now. */
export type PlayZoneVerbEntry = PlayZoneVerb & { count: number }

/** The confirm-first engine behind every whole-zone verb menu (`PlayZoneVerbConfirm` renders it). */
export interface PlayZoneVerbsApi {
  verbs: ComputedRef<PlayZoneVerbEntry[]>
  /** Nothing in the zone: every verb would move zero cards. */
  empty: ComputedRef<boolean>
  /** The verb waiting on its confirm, if any. */
  pending: Ref<PlayZoneVerbEntry | null>
  pendingText: ComputedRef<string>
  ask: (verb: PlayZoneVerbEntry) => void
  confirm: () => void
  cancel: () => void
}

/**
 * "All of this zone" verbs — Wrath of God, Bojuka Bog, Wheel of Fortune, Elixir of Immortality —
 * asked first, then sent.
 *
 * Every one confirms: each moves a whole zone at once, none can be undone by moving back (the
 * order is gone, a token stops existing, a shuffle is a shuffle), and the button that reaches it
 * sits on the table where a stray press is cheap to make. The confirm names the count so
 * "discard 1" and "discard 11" don't read the same. One engine for every menu that offers them
 * — the battlefield's and graveyard's own (`PlayZoneVerbs`) and the hand's run inside the hand
 * menu (`PlayHandMenu`) — so the asking is written once. The words and frames are
 * `lib/playBatch`'s; the sending is the selection engine's (`runZoneVerb`).
 */
export function usePlayZoneVerbs(
  selection: PlaySelection,
  source: MaybeRefOrGetter<PlayZoneVerb['source']>,
): PlayZoneVerbsApi {
  const verbs = computed(() =>
    zoneVerbsFor(toValue(source)).map((verb) => ({
      ...verb,
      count: selection.zoneVerbCount(verb.id),
    })),
  )
  const empty = computed(() => verbs.value.every((verb) => verb.count === 0))
  const pending = ref<PlayZoneVerbEntry | null>(null)
  const pendingText = computed(() =>
    pending.value ? confirmText(pending.value, pending.value.count) : '',
  )

  function ask(verb: PlayZoneVerbEntry) {
    pending.value = verb
  }

  function confirm() {
    const verb = pending.value
    pending.value = null
    if (verb) selection.runZoneVerb(verb.id)
  }

  function cancel() {
    pending.value = null
  }

  return { verbs, empty, pending, pendingText, ask, confirm, cancel }
}
