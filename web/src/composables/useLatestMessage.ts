import { computed, ref, watch } from 'vue'

// One status line over several flows that each keep their own error/notice (a page's engines):
// the newest message wins. A flow's line takes over the moment it is set (an identical line set
// again, after being cleared, takes over again — the watches run synchronously, so a flow's own
// "clear, then say" is seen as two changes); a flow starting work (`busy` turning true) ends
// whatever line is on show, so an older flow's message never sits beside a newer action; and a
// flow clearing its own line clears it here when it is the one on show. A message that isn't
// any flow's state (a dialog's result) is said with `say`.

export type MessageTone = 'error' | 'notice'

export interface LatestMessage {
  tone: MessageTone
  text: string
}

export interface MessageSource {
  error?: () => string
  notice?: () => string
  /** The flow is working: its start ends the line on show. */
  busy?: () => boolean
}

export function useLatestMessage(sources: readonly MessageSource[]) {
  const latest = ref<(LatestMessage & { from: unknown }) | null>(null)

  function track(from: unknown, tone: MessageTone, read: () => string) {
    watch(
      read,
      (text) => {
        if (text) latest.value = { tone, text, from }
        else if (latest.value?.from === from) latest.value = null
      },
      { flush: 'sync' },
    )
  }

  sources.forEach((source, i) => {
    if (source.error) track(`${i}:error`, 'error', source.error)
    if (source.notice) track(`${i}:notice`, 'notice', source.notice)
    if (source.busy) {
      watch(
        source.busy,
        (busy) => {
          if (busy) latest.value = null
        },
        { flush: 'sync' },
      )
    }
  })

  /** Show a line no flow holds (it stays until a newer one, or a flow starts work). */
  function say(text: string, tone: MessageTone = 'notice') {
    latest.value = text ? { tone, text, from: Symbol('said') } : null
  }

  return {
    /** The line on show, or null. */
    message: computed<LatestMessage | null>(() =>
      latest.value ? { tone: latest.value.tone, text: latest.value.text } : null,
    ),
    say,
  }
}
