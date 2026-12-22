import { describe, expect, it } from 'vitest'
import { createCardPresence, type PresenceTick } from '../cardPresence'
import type { Quad } from '../detect'
import { PHASH_BYTES } from '../phash'

const quadAt = (x: number, y = 0.1): Quad => [
  { x, y },
  { x: x + 0.4, y },
  { x: x + 0.4, y: y + 0.6 },
  { x, y: y + 0.6 },
]

/** A hash with its first `bits` bits set — so distances between these are just differences. */
function hashOf(bits: number): Uint8Array {
  const hash = new Uint8Array(PHASH_BYTES)
  for (let i = 0; i < bits; i++) hash[i >> 3]! |= 1 << (i & 7)
  return hash
}
const CARD = hashOf(0)
const OTHER = hashOf(128)

function harness() {
  const presence = createCardPresence()
  let nowMs = 1000
  const tick = (over: Partial<PresenceTick> = {}, ms = 120) => {
    nowMs += ms
    presence.observe({
      nowMs,
      outline: quadAt(0.2),
      detected: true,
      supported: true,
      hash: CARD,
      ...over,
    })
  }
  const ticks = (n: number, over: Partial<PresenceTick> = {}) => {
    for (let i = 0; i < n; i++) tick(over)
  }
  const gone = { outline: null, detected: false, supported: false, hash: OTHER }
  return { presence, tick, ticks, gone }
}

describe('stillness', () => {
  it('needs the outline to hold still for half a second', () => {
    const { presence, ticks } = harness()
    ticks(5) // the first only anchors: 480 ms observed
    expect(presence.ready()).toBe(false)
    ticks(1)
    expect(presence.ready()).toBe(true)
  })

  it('starts over when the card moves, including a slow steady drift', () => {
    const { presence, tick, ticks } = harness()
    ticks(6)
    tick({ outline: quadAt(0.25) })
    expect(presence.ready()).toBe(false)
    for (let i = 0; i < 20; i++) {
      tick({ outline: quadAt(0.25 + i * 0.006) })
      expect(presence.ready()).toBe(false)
    }
  })

  it('neither credits nor forgets the ticks a dropout is bridged for', () => {
    const { presence, ticks } = harness()
    ticks(4) // 360 ms
    ticks(3, { detected: false, supported: false })
    expect(presence.ready()).toBe(false)
    ticks(1) // 480 ms
    expect(presence.ready()).toBe(false)
    ticks(1)
    expect(presence.ready()).toBe(true)
    // …and a bridged tick is never the moment to capture.
    ticks(1, { detected: false, supported: false })
    expect(presence.ready()).toBe(false)
  })

  it('does not take one stalled tick for observed stillness', () => {
    const { presence, tick } = harness()
    tick()
    tick({}, 5000)
    expect(presence.ready()).toBe(false)
  })

  it('has to be earned again after a refused capture, without consuming the card', () => {
    const { presence, ticks } = harness()
    ticks(6)
    presence.rejected()
    expect(presence.ready()).toBe(false)
    expect(presence.fresh()).toBe(true)
    ticks(5)
    expect(presence.ready()).toBe(false)
    ticks(1)
    expect(presence.ready()).toBe(true)
  })
})

describe('a captured card', () => {
  function captured() {
    const h = harness()
    h.ticks(6)
    expect(h.presence.needsHash()).toBe(false)
    h.presence.captured([CARD])
    expect(h.presence.needsHash()).toBe(true)
    return h
  }

  it('stays captured for as long as it is held up', () => {
    const { presence, ticks } = captured()
    ticks(100, { hash: hashOf(60) }) // glare, a finger, a different angle
    expect(presence.fresh()).toBe(false)
    expect(presence.ready()).toBe(false)
  })

  it('survives a short disappearance but not a sustained one', () => {
    const { presence, ticks, gone } = captured()
    ticks(4, gone)
    ticks(1)
    ticks(4, gone) // the clock restarted when it came back
    expect(presence.fresh()).toBe(false)
    ticks(1, gone)
    expect(presence.fresh()).toBe(true)
  })

  it('is not gone while the picture still shows it, however long detection fails', () => {
    const { presence, ticks, gone } = captured()
    ticks(50, { ...gone, hash: hashOf(20) })
    expect(presence.fresh()).toBe(false)
  })

  it('ignores a stray unconfirmed quad in either direction', () => {
    const { presence, ticks, gone } = captured()
    const stray = { outline: null, detected: true, supported: false, hash: null }
    ticks(50, stray)
    expect(presence.fresh()).toBe(false)
    ticks(4, gone)
    ticks(1, stray)
    ticks(1, gone)
    expect(presence.fresh()).toBe(true)
  })

  it('gives way to another card dropped on top without the outline ever vanishing', () => {
    const { presence, ticks } = captured()
    ticks(2, { hash: OTHER })
    expect(presence.fresh()).toBe(false)
    ticks(1, { hash: OTHER })
    expect(presence.fresh()).toBe(true)
    expect(presence.ready()).toBe(true) // the outline never moved, so it is steady already
  })

  it('is not replaced by a hand passing over — different, but never settled', () => {
    const { presence, tick } = captured()
    for (let i = 0; i < 12; i++) tick({ hash: hashOf(i % 2 ? 90 : 190) })
    expect(presence.fresh()).toBe(false)
  })

  it('needs the change on consecutive ticks', () => {
    const { presence, ticks } = captured()
    for (let i = 0; i < 5; i++) {
      ticks(2, { hash: OTHER })
      ticks(1)
    }
    expect(presence.fresh()).toBe(false)
  })

  it('is the same card when turned upside down in place', () => {
    const { presence, ticks } = harness()
    ticks(6)
    presence.captured([CARD, OTHER])
    ticks(20, { hash: OTHER })
    expect(presence.fresh()).toBe(false)
  })

  it('counts as new again once released, after being held still anew', () => {
    const { presence, ticks } = captured()
    ticks(6)
    presence.release()
    expect(presence.fresh()).toBe(true)
    expect(presence.needsHash()).toBe(false)
    expect(presence.ready()).toBe(false)
    ticks(5)
    expect(presence.ready()).toBe(false)
    ticks(1)
    expect(presence.ready()).toBe(true)
  })

  it('can tell its own picture, either way up, from another', () => {
    const { presence } = harness()
    expect(presence.shows(CARD)).toBe(false) // nothing captured yet
    presence.captured([CARD, OTHER])
    expect(presence.shows(hashOf(67))).toBe(true)
    expect(presence.shows(hashOf(190))).toBe(true)
    expect(presence.shows(hashOf(200))).toBe(false)
    presence.release()
    expect(presence.shows(CARD)).toBe(false)
  })

  it('is still captured after the camera stopped and resumed over it', () => {
    const { presence, ticks, gone } = captured()
    ticks(4, gone)
    presence.interrupted()
    ticks(4, gone) // the paused time and the misses before it don't add up
    expect(presence.fresh()).toBe(false)
    ticks(2, gone)
    expect(presence.fresh()).toBe(true)
  })
})
