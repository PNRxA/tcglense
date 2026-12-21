import { describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import ScanCommitNotice from '../ScanCommitNotice.vue'
import type { ScanCommitProblem } from '@/composables/useScanSession'

function mountNotice(problem: ScanCommitProblem | null, destinationNotice: string | null = null) {
  return mount(ScanCommitNotice, {
    props: { problem, undoProblems: [], disabled: false, destinationNotice },
  })
}

describe('ScanCommitNotice', () => {
  it('shows a refusal with its reason and the way out, never as a connection problem', () => {
    const wrapper = mountNotice({ code: 'refused', message: 'The binder is full.' })
    const text = wrapper.text()
    expect(text).toContain('The binder is full.')
    expect(text).toContain('Discard this card or choose another destination.')
    expect(text).not.toContain('connection')
  })

  it('words only a transport failure as a connection problem, keeping its message', () => {
    const wrapper = mountNotice({ code: 'failed', message: "Couldn't place the last card." })
    expect(wrapper.find('[data-testid="scan-commit-failed"]').text()).toBe(
      "Couldn't place the last card. Check your connection and try again.",
    )
  })

  it('says when the destination was no longer available', () => {
    const wrapper = mountNotice(null, 'That binder is no longer available.')
    expect(wrapper.find('[data-testid="scan-destination-notice"]').text()).toBe(
      'That binder is no longer available.',
    )
  })
})
