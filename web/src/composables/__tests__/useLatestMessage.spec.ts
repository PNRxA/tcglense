import { describe, expect, it } from 'vitest'
import { ref } from 'vue'
import { useLatestMessage } from '@/composables/useLatestMessage'

// The binder page's one status line over its flows (editor, rearrange, gaps, import): the
// newest message wins, whichever flow it came from — an older line never masks a later one.

function flows() {
  const editor = { error: ref(''), busy: ref(false) }
  const arrange = { error: ref(''), notice: ref(''), busy: ref(false) }
  const gaps = { error: ref(''), notice: ref(''), busy: ref(false) }
  const status = useLatestMessage([
    { error: () => editor.error.value, busy: () => editor.busy.value },
    {
      error: () => arrange.error.value,
      notice: () => arrange.notice.value,
      busy: () => arrange.busy.value,
    },
    { error: () => gaps.error.value, notice: () => gaps.notice.value, busy: () => gaps.busy.value },
  ])
  return { editor, arrange, gaps, status }
}

describe('useLatestMessage', () => {
  it("a later flow's notice replaces an earlier flow's refusal", () => {
    const { arrange, gaps, status } = flows()
    arrange.error.value = 'Slot 3 is in the way.'
    expect(status.message.value).toEqual({ tone: 'error', text: 'Slot 3 is in the way.' })
    // "Fill gaps": the gaps flow starts (the stale refusal goes), then reports.
    gaps.busy.value = true
    expect(status.message.value).toBeNull()
    gaps.busy.value = false
    gaps.notice.value = 'Filled 2 gaps from your collection.'
    expect(status.message.value).toEqual({
      tone: 'notice',
      text: 'Filled 2 gaps from your collection.',
    })
    // The arrange error is still in its own state, but never comes back on its own.
    expect(arrange.error.value).toBe('Slot 3 is in the way.')
  })

  it("an import's notice replaces an arrange notice, and a later error replaces it", () => {
    const { editor, arrange, status } = flows()
    arrange.notice.value = 'Shifted 4 cards and gaps.'
    status.say('Imported 12 cards from Alpha.')
    expect(status.message.value).toEqual({ tone: 'notice', text: 'Imported 12 cards from Alpha.' })
    editor.error.value = 'Could not move the card.'
    expect(status.message.value?.text).toBe('Could not move the card.')
  })

  it('the same line said again takes over again; clearing it clears only its own', () => {
    const { arrange, gaps, status } = flows()
    arrange.notice.value = 'Moved 2 cards and gaps.'
    gaps.notice.value = 'Filled 1 gap from your collection.'
    // A rearrangement clears its line, then says the same thing again: it is the newest.
    arrange.notice.value = ''
    expect(status.message.value?.text).toBe('Filled 1 gap from your collection.')
    arrange.notice.value = 'Moved 2 cards and gaps.'
    expect(status.message.value?.text).toBe('Moved 2 cards and gaps.')
    // The gaps flow clearing its (no longer shown) line leaves the arrange one.
    gaps.notice.value = ''
    expect(status.message.value?.text).toBe('Moved 2 cards and gaps.')
    // Leaving rearrange mode clears the arrange line, which was on show.
    arrange.notice.value = ''
    expect(status.message.value).toBeNull()
  })

  it('a flow starting work ends the line on show, even one it did not say', () => {
    const { editor, status } = flows()
    status.say('Imported 3 cards from Beta.')
    editor.busy.value = true
    expect(status.message.value).toBeNull()
  })
})
