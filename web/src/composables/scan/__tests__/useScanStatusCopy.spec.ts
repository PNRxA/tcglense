import type { ScanStatusInput } from '@/composables/scan/useScanStatusCopy'
import { makeCard } from '@/test/fixtures'
import { describe, expect, it } from 'vitest'
import { defineComponent, ref } from 'vue'
import { mount } from '@vue/test-utils'
import { useScanStatusCopy } from '@/composables/scan/useScanStatusCopy'
import type { ScanCommitProblem } from '@/composables/useScanSession'
import type { ScanDestinationInfo } from '@/composables/scan/types'

function statusWith(overrides: Partial<ScanStatusInput>) {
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
          commitProblem: ref(null),
          ownedError: ref(false),
          scanProblem: ref(null),
          selectedCard: ref(null),
          pendingCopies: ref(0),
          copyOffered: ref(false),
          handsFree: ref(false),
          uncertain: ref(false),
          held: ref(false),
          printsError: ref(false),
          ...overrides,
        })
        return () => null
      },
    }),
  )
  return copy.statusHint.value
}

const statusFor = (problem: ScanCommitProblem) => statusWith({ commitProblem: ref(problem) })

const matched = {
  match: ref({ ocrName: 'Sol Ring', hint: {}, candidates: ['Sol Ring'], name: 'Sol Ring' }),
  selectedCard: ref(
    makeCard('sol', { name: 'Sol Ring', set_code: 'c21', collector_number: '263' }),
  ),
  cardDetected: ref(true),
}

describe('useScanStatusCopy', () => {
  it('names the printing, and the copies, of a hands-free match', () => {
    const handsFree = ref(true)
    expect(statusWith({ ...matched, handsFree, pendingCopies: ref(1) })).toBe(
      'Sol Ring (C21 #263). Show the next card to add it.',
    )
    expect(statusWith({ ...matched, handsFree, pendingCopies: ref(2) })).toBe(
      'Sol Ring (C21 #263), 2 copies. Show the next card to add them.',
    )
  })

  it('asks for a check of an uncertain match, over everything a match would say', () => {
    const uncertain = ref(true)
    expect(statusWith({ ...matched, uncertain, copyOffered: ref(true) })).toBe(
      'Not sure about this one: Sol Ring (C21 #263). Check the match.',
    )
    expect(statusWith({ ...matched, uncertain, handsFree: ref(true) })).toBe(
      'Not sure about this one: Sol Ring (C21 #263). Check the match, then add or discard it to go on.',
    )
  })

  it('hands-free, never promises to add what the next card will not add', () => {
    const handsFree = ref(true)
    expect(statusWith({ ...matched, handsFree, pendingCopies: ref(0) })).toBe(
      'Sol Ring (C21 #263). No copies to add. Show the next card.',
    )
    expect(statusWith({ ...matched, handsFree, selectedCard: ref(null) })).toBe(
      "No printings found for Sol Ring, so it won't be added. Discard it or add it by name.",
    )
  })

  it.each([true, false])('says when the printings failed to load (hands-free %s)', (on) => {
    const hint = statusWith({
      ...matched,
      selectedCard: ref(null),
      advanceReady: ref(false),
      printsError: ref(true),
      handsFree: ref(on),
    })
    expect(hint).toBe(
      "Couldn't load the printings of Sol Ring. Open the review to retry or discard it.",
    )
  })

  it('promises to check a held card only while it is in view', () => {
    const scanProblem = ref('uncertain' as const)
    const held = statusWith({ ...matched, scanProblem, held: ref(true) })
    const gone = statusWith({ ...matched, scanProblem, held: ref(false) })
    expect(held).toContain('to check it')
    expect(gone).toContain('then show it again')
    expect(
      statusWith({ ...matched, handsFree: ref(true), held: ref(true), pendingCopies: ref(1) }),
    ).toBe('Sol Ring (C21 #263). Add or discard it, and the card in view is scanned next.')
  })

  it('says a repeat scan was not counted', () => {
    expect(statusWith({ ...matched, copyOffered: ref(true), pendingCopies: ref(1) })).toBe(
      'Same card again: Sol Ring (C21 #263). Not counted twice.',
    )
  })

  it('hands-free, says how to retry a card the camera already counts as read', () => {
    const scanProblem = ref('unrecognized' as const)
    expect(statusWith({ scanProblem, handsFree: ref(true) })).toBe(
      "That card wasn't recognised. Lift it and show it again, or tap Scan.",
    )
  })

  it('words every scan failure differently', () => {
    const codes = ['unrecognized', 'offline', 'server', 'rate_limited', 'unavailable'] as const
    const hints = codes.map((code) => statusWith({ scanProblem: ref(code) }))
    expect(new Set(hints).size).toBe(codes.length)
    expect(hints[hints.length - 1]).toContain('by name')
  })

  it('says a refusal’s reason and the way out, not "check your connection"', () => {
    const hint = statusFor({ code: 'refused', message: 'The binder is full.' })
    expect(hint).toBe('The binder is full. Discard it or choose another destination.')
  })

  it('keeps the connection wording for a transport failure', () => {
    const hint = statusFor({ code: 'failed', message: "Couldn't place the last card." })
    expect(hint).toBe("Couldn't place the last card. Check your connection and retry.")
  })
})
