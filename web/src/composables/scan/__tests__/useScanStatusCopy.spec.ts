import { describe, expect, it } from 'vitest'
import { defineComponent, ref } from 'vue'
import { mount } from '@vue/test-utils'
import { useScanStatusCopy } from '@/composables/scan/useScanStatusCopy'
import type { ScanCommitProblem } from '@/composables/useScanSession'
import type { ScanDestinationInfo } from '@/composables/scan/types'

function statusFor(problem: ScanCommitProblem) {
  let copy!: ReturnType<typeof useScanStatusCopy>
  const destination = ref<ScanDestinationInfo>({
    key: { kind: 'binder', binderId: 3, gapsOnly: false },
    name: 'Trade binder',
    phrase: 'Trade binder',
  })
  mount(
    defineComponent({
      setup() {
        copy = useScanStatusCopy({
          game: ref('mtg'),
          log: ref([]),
          addedCount: ref(0),
          match: ref(null),
          destination,
          advanceReady: ref(true),
          cardDetected: ref(false),
          processing: ref(false),
          finalizing: ref(false),
          stopping: ref(false),
          undoing: ref(false),
          resolving: ref(false),
          captureRejected: ref(false),
          commitProblem: ref(problem),
          ownedError: ref(false),
          unrecognized: ref(false),
        })
        return () => null
      },
    }),
  )
  return copy.statusHint.value
}

describe('useScanStatusCopy', () => {
  it('says a refusal’s reason and the way out, not "check your connection"', () => {
    const hint = statusFor({ code: 'refused', message: 'The binder is full.' })
    expect(hint).toBe('The binder is full. Discard it or choose another destination.')
  })

  it('keeps the connection wording for a transport failure', () => {
    const hint = statusFor({ code: 'failed', message: "Couldn't place the last card." })
    expect(hint).toBe("Couldn't place the last card. Check your connection and retry.")
  })
})
