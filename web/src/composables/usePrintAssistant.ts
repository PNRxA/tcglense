import { computed, onScopeDispose, ref, watch, type Ref } from 'vue'
import { MAX_ASSIST_REQUEST_CHARS, MAX_VOICE_CLIP_BYTES } from '@/lib/api'
import { assistErrorMessage } from '@/lib/printers'
import {
  useAssistPrintMutation,
  useTranscribePrintRequestMutation,
} from '@/composables/printerQueries'
import { usePrintProposals } from '@/composables/usePrintProposals'
import { useVoiceRecorder } from '@/composables/useVoiceRecorder'

// The engine behind the print assistant's dialog: a typed or spoken request, the assistant's
// answer, and its proposals (`usePrintProposals`), which only the user's Print queues. A clip
// becomes text in the field and is then asked like a typed request. An answer that arrives
// after the dialog closed, or after a newer request, is dropped.

export interface PrintAssistantContext {
  game: string
  /** The life-counter game being played, so its decks' tokens can be found by "my commander". */
  lifeSessionId?: number
}

export function usePrintAssistant(
  open: Readonly<Ref<boolean>>,
  context: Readonly<Ref<PrintAssistantContext>>,
) {
  const assist = useAssistPrintMutation()
  const transcribe = useTranscribePrintRequestMutation()
  const list = usePrintProposals(() => context.value.game)

  const text = ref('')
  const phase = ref<'idle' | 'transcribing' | 'asking'>('idle')
  /** What the assistant said, once it has answered. */
  const answer = ref<string | null>(null)
  const requestError = ref<string | null>(null)

  const recorder = useVoiceRecorder((clip) => void hear(clip))

  /** The request in flight; aborting it also marks its result as not wanted. */
  let current: AbortController | null = null

  function drop() {
    current?.abort()
    current = null
    phase.value = 'idle'
  }

  /** Run one request as the current one: its value, or null when it failed or was dropped. */
  async function run<T>(
    step: 'transcribing' | 'asking',
    call: (signal: AbortSignal) => Promise<T>,
  ): Promise<T | null> {
    const mine = new AbortController()
    current = mine
    phase.value = step
    requestError.value = null
    try {
      const value = await call(mine.signal)
      return current === mine ? value : null
    } catch (err) {
      if (current === mine) requestError.value = assistErrorMessage(err)
      return null
    } finally {
      if (current === mine) drop()
    }
  }

  const request = computed(() => text.value.trim())
  const busy = computed(
    () => phase.value !== 'idle' || recorder.state.value !== 'idle' || list.printing.value,
  )
  const canAsk = computed(() => request.value.length > 0 && !busy.value)

  /** Ask for prints; the answer replaces the last one and its proposals. */
  async function ask() {
    if (!canAsk.value) return
    recorder.cancel()
    answer.value = null
    list.replace([])
    const body = {
      request: request.value,
      game: context.value.game,
      life_session_id: context.value.lifeSessionId,
    }
    const reply = await run('asking', (signal) => assist.mutateAsync({ body, signal }))
    if (!reply) return
    answer.value = reply.message
    list.replace(reply.proposals)
  }

  /** Ask by voice: the words land in the field, then are asked. */
  async function hear(clip: Blob) {
    if (clip.size > MAX_VOICE_CLIP_BYTES) {
      requestError.value = 'That recording is too large. Try a shorter one, or type instead.'
      return
    }
    const { lifeSessionId } = context.value
    const heard = await run('transcribing', (signal) =>
      transcribe.mutateAsync({ clip, lifeSessionId, signal }),
    )
    if (!heard) return
    text.value = heard.text.slice(0, MAX_ASSIST_REQUEST_CHARS)
    await ask()
  }

  /** The microphone button: start, or stop and ask. */
  function toggleRecording() {
    if (recorder.state.value !== 'idle') return recorder.stop()
    if (busy.value) return
    requestError.value = null
    void recorder.start()
  }

  // Closing lets go of the microphone and of any request; prints being queued carry on (they
  // were confirmed), so the next open shows how they went, finished or not, rather than a blank
  // form: nothing else says that one was refused, or may have printed.
  let unseen = false
  watch(open, (isOpen) => {
    recorder.cancel()
    drop()
    if (!isOpen) {
      unseen = list.printing.value
      return
    }
    // The dialog stays mounted between opens, so nothing else refreshes the printers.
    list.refreshPrinters()
    if (unseen) {
      unseen = false
      return
    }
    text.value = ''
    answer.value = null
    requestError.value = null
    list.replace([])
  })
  onScopeDispose(drop)

  return {
    text,
    phase,
    answer,
    error: computed(() => recorder.error.value ?? requestError.value),
    recording: recorder.state,
    busy,
    canAsk,
    ask,
    toggleRecording,
    list,
  }
}
