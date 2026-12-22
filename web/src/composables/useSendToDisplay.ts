import { computed, ref, watch, type Ref } from 'vue'
import type { CardDisplay } from '@/lib/api'
import { hasFaceImages } from '@/lib/cardFaces'
import { displaySendErrorMessage, faceLabel, isDisplayRefusal } from '@/lib/cardDisplays'
import {
  useCardDisplays,
  useDisplayPreviewQuery,
  useSendDisplayCardMutation,
} from '@/composables/cardDisplayQueries'
import { useDeviceChoice } from '@/composables/useDeviceChoice'
import { useCardDisplayPreferencesStore } from '@/stores/cardDisplayPreferences'

/** What the dialog needs of a card (the detail page's `Card` fits). */
export interface DisplayableCard {
  id: string
  name: string
  layout: string | null
  faces: readonly { name: string | null }[]
}

// The engine of the "Send to display" dialog: which display (remembering the last one), which
// face (only a card whose faces have images of their own), that display's preview, and the
// send. Opening the dialog starts it over.
export function useSendToDisplay(
  game: () => string,
  card: () => DisplayableCard,
  open: Readonly<Ref<boolean>>,
) {
  const { displays } = useCardDisplays()
  const prefs = useCardDisplayPreferencesStore()
  const { device: display, selectedId } = useDeviceChoice(displays, () => prefs.lastDisplayId)

  const faces = computed(() =>
    hasFaceImages(card())
      ? card().faces.map((face, index) => ({ value: String(index), label: faceLabel(face, index) }))
      : [],
  )
  /** The chosen face as a `<Select>` value. */
  const face = ref('0')

  const preview = useDisplayPreviewQuery(
    () =>
      display.value && {
        display: display.value,
        game: game(),
        cardId: card().id,
        face: Number(face.value),
      },
    open,
  )

  const mutation = useSendDisplayCardMutation()
  const sent = ref<CardDisplay | null>(null)
  const sendError = ref<string | null>(null)
  // Set synchronously on entry, so a second submit in the same tick is refused too.
  let inFlight = false
  // Bumped by every reset, so a send that settles after one (the dialog was reopened, the
  // selection changed under it) doesn't put its outcome on a choice it wasn't made for.
  let generation = 0

  function reset() {
    generation += 1
    sent.value = null
    sendError.value = null
  }

  watch(open, (isOpen) => {
    if (!isOpen) return
    face.value = '0'
    reset()
  })
  // Another display or face is another thing to send.
  watch([selectedId, face], reset)

  /** A preview still loading, or an image that can't be had just now, doesn't block sending
   *  (the display fetches its own frame later); a card the server refuses does. */
  const canSend = computed(
    () =>
      display.value !== null &&
      sent.value === null &&
      !mutation.isPending.value &&
      !isDisplayRefusal(preview.error.value),
  )

  async function send() {
    const target = display.value
    if (!target || !canSend.value || inFlight) return
    inFlight = true
    sendError.value = null
    const started = generation
    try {
      const result = await mutation.mutateAsync({
        displayId: target.id,
        game: game(),
        cardId: card().id,
        face: Number(face.value),
      })
      prefs.remember(target.id)
      if (started === generation) sent.value = result
    } catch (err) {
      // A display unpaired elsewhere drops out of the refetched list, which moves the selection
      // by itself: that failure is still worth saying.
      const gone = !displays.value.some((d) => d.id === target.id)
      if (started === generation || gone) sendError.value = displaySendErrorMessage(err)
    } finally {
      inFlight = false
    }
  }

  return {
    displays,
    display,
    selectedId,
    faces,
    face,
    preview,
    sent,
    sendError,
    sending: mutation.isPending,
    canSend,
    send,
  }
}
