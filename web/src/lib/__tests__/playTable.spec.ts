import { describe, expect, it } from 'vitest'
import {
  PLAY_DRAG_THRESHOLD,
  battlefieldLayout,
  cardAriaLabel,
  cardPlacement,
  clampFraction,
  counterChips,
  exceedsDragThreshold,
  faceDownLookLabel,
  fanLayout,
  logLine,
  mayActOn,
  menuActionsFor,
  parseCount,
  pointToFraction,
  zoneLabel,
} from '@/lib/playTable'
import type { PlayCardView, PlayLogEntry, PlaySeatSnapshot, PlayZone } from '@/lib/api/play'

// The table's decisions, without a table.
//
// The two that matter most are the menu matrix (what a card may even offer, which is six zones
// × mine/theirs × two formats and unreadable as markup) and the coordinate maths every drop
// goes through — both are the kind of thing that breaks silently in a component test because
// "the menu rendered" and "the menu rendered the right things" look the same from outside.

function card(overrides: Partial<PlayCardView> = {}): PlayCardView {
  return {
    id: 1,
    def: {
      card_id: 'abc',
      game: 'mtg',
      name: 'Sol Ring',
      faces: [
        {
          name: 'Sol Ring',
          mana_cost: '{1}',
          type_line: 'Artifact',
          oracle_text: null,
          power: null,
          toughness: null,
          loyalty: null,
        },
      ],
      back_image: false,
      has_image: true,
      colors: [],
      cmc: 1,
      is_commander: false,
      is_token: false,
    },
    owner: 1,
    controller: 1,
    zone: 'battlefield',
    tapped: false,
    face_down: false,
    face_index: 0,
    revealed: false,
    counters: {},
    x: 0.5,
    y: 0.5,
    attached_to: null,
    power_toughness: null,
    visible_to: null,
    ...overrides,
  }
}

function ids(zone: PlayZone, mine = true, format = 'commander', overrides = {}) {
  return menuActionsFor(card(overrides), zone, mine, format).map((action) => action.id)
}

describe('pointToFraction', () => {
  const rect = { left: 100, top: 50, width: 400, height: 200 }

  it('reads a pointer as a fraction of the board it is over', () => {
    expect(pointToFraction(rect, 300, 150)).toEqual({ x: 0.5, y: 0.5 })
    expect(pointToFraction(rect, 100, 50)).toEqual({ x: 0, y: 0 })
  })

  it('clamps a pointer dragged past the edge rather than storing an off-board card', () => {
    // The wire contract is 0..1; a card dropped past the right edge belongs at the edge,
    // not at 1.4 where nobody would ever see it again.
    expect(pointToFraction(rect, 900, 500)).toEqual({ x: 1, y: 1 })
    expect(pointToFraction(rect, -50, -50)).toEqual({ x: 0, y: 0 })
  })

  it('answers the centre for a board that has not laid out yet', () => {
    expect(pointToFraction({ left: 0, top: 0, width: 0, height: 0 }, 10, 10)).toEqual({
      x: 0.5,
      y: 0.5,
    })
  })
})

describe('clampFraction', () => {
  it('refuses NaN as well as out-of-range', () => {
    expect(clampFraction(Number.NaN)).toBe(0)
    expect(clampFraction(-1)).toBe(0)
    expect(clampFraction(2)).toBe(1)
    expect(clampFraction(0.25)).toBe(0.25)
  })
})

describe('exceedsDragThreshold', () => {
  it('treats a press that barely moved as a click, not a drag', () => {
    expect(exceedsDragThreshold(2, 2)).toBe(false)
    expect(exceedsDragThreshold(PLAY_DRAG_THRESHOLD, 0)).toBe(true)
    expect(exceedsDragThreshold(0, -PLAY_DRAG_THRESHOLD)).toBe(true)
  })
})

describe('fanLayout', () => {
  it('lays a small hand out with a gap and no overlap', () => {
    const fan = fanLayout(3, 1000, 100)
    expect(fan.overlapped).toBe(false)
    expect(fan.step).toBeGreaterThan(100)
    expect(fan.width).toBe(fan.step * 2 + 100)
  })

  it('overlaps only as much as it has to', () => {
    const fan = fanLayout(10, 500, 100)
    expect(fan.overlapped).toBe(true)
    expect(fan.width).toBeCloseTo(500, 5)
    expect(fan.step).toBeCloseTo((500 - 100) / 9, 5)
  })

  it('stops compressing at a floor, so a huge hand scrolls instead of stacking', () => {
    // Twenty cards in 200px would need a 5px step — the cards' names would be gone.
    const fan = fanLayout(20, 200, 100)
    expect(fan.step).toBeCloseTo(22, 5)
    expect(fan.width).toBeGreaterThan(200)
  })

  it('has nothing to lay out for an empty hand', () => {
    expect(fanLayout(0, 500, 100)).toEqual({ step: 0, width: 0, overlapped: false })
  })
})

describe('battlefieldLayout', () => {
  it('leaves free permanents where they are', () => {
    const items = battlefieldLayout([card({ id: 1, x: 0.2, y: 0.8 })])
    expect(items[0]).toMatchObject({ x: 0.2, y: 0.8, depth: 0 })
  })

  it('offsets an attached card and paints it behind its host', () => {
    const host = card({ id: 1, x: 0.4, y: 0.4 })
    const aura = card({ id: 2, x: 0.9, y: 0.9, attached_to: 1 })
    const items = battlefieldLayout([host, aura])
    const drawn = items.map((item) => item.card.id)
    // Deepest first: the host is painted last, so it stays readable.
    expect(drawn).toEqual([2, 1])
    const attached = items.find((item) => item.card.id === 2)
    expect(attached?.depth).toBe(1)
    expect(attached?.x).toBeCloseTo(0.412, 5)
    expect(attached?.y).toBeCloseTo(0.43, 5)
    expect(attached!.z).toBeLessThan(items.find((item) => item.card.id === 1)!.z)
  })

  it('paints lower cards over higher ones without reordering the DOM', () => {
    // Where rows overlap, a lower card covers the bottom of the one above, so every title bar
    // stays visible — through the z-index, not the DOM order: a drag streams positions, and
    // moving keyed nodes mid-gesture can drop the pointer capture.
    const lower = card({ id: 1, x: 0.2, y: 0.8 })
    const upper = card({ id: 2, x: 0.2, y: 0.6 })
    const top = card({ id: 3, x: 0.2, y: 0.2 })
    const items = battlefieldLayout([lower, upper, top])
    expect(items.map((item) => item.card.id)).toEqual([1, 2, 3])
    const zIndex = new Map(items.map((item) => [item.card.id, item.zIndex]))
    expect(zIndex.get(1)!).toBeGreaterThan(zIndex.get(2)!)
    expect(zIndex.get(2)!).toBeGreaterThan(zIndex.get(3)!)
  })

  it('keeps an attachment painted below its host whatever their heights', () => {
    const host = card({ id: 1, x: 0.4, y: 0.1 })
    const aura = card({ id: 2, attached_to: 1 })
    const items = battlefieldLayout([host, aura])
    const zIndex = new Map(items.map((item) => [item.card.id, item.zIndex]))
    expect(zIndex.get(2)!).toBeLessThan(zIndex.get(1)!)
  })

  it('survives an attachment cycle instead of looping forever', () => {
    // Nothing is rules-enforced at this table, so the server will happily store a cycle.
    const a = card({ id: 1, attached_to: 2 })
    const b = card({ id: 2, attached_to: 1 })
    expect(battlefieldLayout([a, b])).toHaveLength(2)
  })
})

describe('menuActionsFor', () => {
  it('offers a battlefield permanent its state, counters and every destination', () => {
    const actions = ids('battlefield')
    expect(actions).toContain('tap')
    expect(actions).toContain('face_down')
    expect(actions).toContain('plus_one')
    expect(actions).toContain('attach')
    expect(actions).toContain('clone')
    expect(actions).toContain('to_graveyard')
    expect(actions).toContain('to_command')
    // A permanent is already on the battlefield; "play" would be a no-op.
    expect(actions).not.toContain('play')
  })

  it('flips tap/untap and face up/down to whichever is the opposite of now', () => {
    expect(ids('battlefield', true, 'commander', { tapped: true })).toContain('untap')
    expect(ids('battlefield', true, 'commander', { tapped: true })).not.toContain('tap')
    expect(ids('battlefield', true, 'commander', { face_down: true })).toContain('face_up')
  })

  it('offers detach instead of attach once a card is attached', () => {
    const actions = ids('battlefield', true, 'commander', { attached_to: 9 })
    expect(actions).toContain('detach')
    expect(actions).not.toContain('attach')
  })

  it('offers a hand card the two ways to play it and revealing, but never tapping', () => {
    const actions = ids('hand')
    expect(actions).toEqual(
      expect.arrayContaining(['play', 'play_face_down', 'reveal', 'to_library_bottom']),
    )
    expect(actions).not.toContain('tap')
    // You can't send a card to the hand it is already in.
    expect(actions).not.toContain('to_hand')
  })

  it('calls playing from the command zone casting', () => {
    const actions = menuActionsFor(card({ zone: 'command' }), 'command', true, 'commander')
    expect(actions.find((action) => action.id === 'play')?.label).toBe('Cast')
  })

  it('offers someone else only what the engine would actually allow', () => {
    // Their permanent: take control of it, or look at it. Nothing else would be accepted.
    expect(ids('battlefield', false)).toEqual(['take_control', 'view'])
    expect(ids('graveyard', false)).toEqual(['view'])
    // Their hand isn't even visible, so there is nothing to offer at all.
    expect(ids('hand', false)).toEqual([])
  })

  it('hides the command zone outside Commander', () => {
    expect(ids('battlefield', true, 'constructed')).not.toContain('to_command')
    expect(ids('battlefield', true, 'commander')).toContain('to_command')
  })

  it('only steps loyalty on something that has loyalty', () => {
    expect(ids('battlefield')).not.toContain('loyalty_up')
    const planeswalker = card({
      def: {
        ...card().def!,
        faces: [
          {
            name: 'Jace',
            mana_cost: '{1}{U}',
            type_line: 'Planeswalker',
            oracle_text: null,
            power: null,
            toughness: null,
            loyalty: '3',
          },
        ],
      },
    })
    expect(
      menuActionsFor(planeswalker, 'battlefield', true, 'commander').map((a) => a.id),
    ).toContain('loyalty_up')
  })

  it('only offers transform to a card with a second face', () => {
    expect(ids('battlefield')).not.toContain('transform')
    const dfc = card({
      def: { ...card().def!, faces: [card().def!.faces[0]!, card().def!.faces[0]!] },
    })
    expect(menuActionsFor(dfc, 'battlefield', true, 'commander').map((a) => a.id)).toContain(
      'transform',
    )
  })

  it('marks a token leaving the battlefield as destructive — it stops existing', () => {
    const token = card({ def: { ...card().def!, is_token: true } })
    const actions = menuActionsFor(token, 'battlefield', true, 'commander')
    expect(actions.find((action) => action.id === 'to_graveyard')?.destructive).toBe(true)
    expect(actions.find((action) => action.id === 'tap')?.destructive).toBeUndefined()
  })
})

describe('a face-down card in exile', () => {
  // Seats: 1 = me (Ana), 2 = Bo, 3 = Cy. The card is owned by `owner`; `visible_to` is the one
  // seat the server sent its def to. A seat that may not look gets `def: null` (the scrubbed
  // view), so every fixture here mirrors what that seat's socket would actually carry.
  const SEATS = [
    { id: 1, name: 'Ana' },
    { id: 2, name: 'Bo' },
    { id: 3, name: 'Cy' },
  ]
  const viewer = (seatId: number | null) => ({ seatId, seats: SEATS })
  function exiled(owner: number, visibleTo: number | null, me: number | null) {
    return card({
      zone: 'exile',
      face_down: true,
      owner,
      controller: owner,
      visible_to: visibleTo,
      x: 0,
      y: 0,
      def: me !== null && visibleTo === me ? card().def : null,
    })
  }
  function menu(owner: number, visibleTo: number | null, me: number | null, format = 'commander') {
    const subject = exiled(owner, visibleTo, me)
    return menuActionsFor(subject, 'exile', subject.controller === me, format, viewer(me))
  }
  const labels = (actions: ReturnType<typeof menu>) => actions.map((a) => a.label)

  it('answers to its owner and to its looker, and to nobody else', () => {
    expect(mayActOn(exiled(1, 1, 1), 1)).toBe(true)
    expect(mayActOn(exiled(1, 2, 1), 1)).toBe(true) // owner who may not look
    expect(mayActOn(exiled(2, 1, 1), 1)).toBe(true) // looker who is not the owner (Gonti)
    expect(mayActOn(exiled(2, 3, 1), 1)).toBe(false) // a third seat
    expect(mayActOn(exiled(2, null, null), null)).toBe(false) // a spectator
    // The widening is face-down exile only: a face-up exiled card of theirs stays theirs.
    expect(mayActOn({ ...exiled(2, null, 1), face_down: false }, 1)).toBe(false)
  })

  it('gives the owner who may look every verb, owner-worded, and no transform', () => {
    const actions = menu(1, 1, 1)
    expect(actions.map((a) => a.id)).toEqual([
      'face_up',
      'play',
      'play_face_down',
      'let_look',
      'let_look',
      'let_look',
      'to_hand',
      'to_library_top',
      'to_library_bottom',
      'to_graveyard',
      'to_command',
      'view',
    ])
    expect(labels(actions)).toContain('To hand')
    expect(actions.filter((a) => a.id === 'let_look').map((a) => [a.label, a.seat])).toEqual([
      ['Let Bo look', 2],
      ['Let Cy look', 3],
      ['Let nobody look', null],
    ])
  })

  it('never offers transform, even for a double-faced card', () => {
    const subject = exiled(1, 1, 1)
    const dfc = {
      ...subject,
      def: { ...subject.def!, faces: [...subject.def!.faces, ...subject.def!.faces] },
    }
    expect(
      menuActionsFor(dfc, 'exile', true, 'commander', viewer(1)).map((a) => a.id),
    ).not.toContain('transform')
  })

  it('lets an owner who may not look act, take the look back, but not view it', () => {
    const actions = menu(1, 2, 1)
    expect(actions.map((a) => a.id)).toContain('face_up')
    expect(actions.map((a) => a.id)).not.toContain('view')
    expect(actions.filter((a) => a.id === 'let_look').map((a) => [a.label, a.seat])).toEqual([
      ['Let Cy look', 3],
      ['Look at it myself', 1],
      ['Let nobody look', null],
    ])
  })

  it('offers an owner of a card nobody may look at the look for any seat, themselves included', () => {
    const looks = menu(1, null, 1).filter((a) => a.id === 'let_look')
    expect(looks.map((a) => a.seat)).toEqual([2, 3, 1])
  })

  it("words a looker's moves as the owner's zones — that is where they land", () => {
    const actions = menu(2, 1, 1)
    expect(labels(actions)).toEqual(
      expect.arrayContaining([
        'Turn face up',
        'Play',
        "To owner's hand",
        "To top of owner's library",
        "To bottom of owner's library",
        "To owner's graveyard",
        "To owner's command zone",
        'View larger',
      ]),
    )
    // The looker can hand it back to the owner, or on, but is not offered itself.
    expect(actions.filter((a) => a.id === 'let_look').map((a) => a.seat)).toEqual([2, 3, null])
  })

  it('offers a third seat and a spectator nothing at all, not even a look', () => {
    expect(menu(2, 3, 1)).toEqual([])
    expect(menu(2, 2, null)).toEqual([])
  })

  it('hides the command zone outside Commander here too', () => {
    expect(menu(1, 1, 1, 'constructed').map((a) => a.id)).not.toContain('to_command')
  })

  it('says who may look, from the public visible_to', () => {
    expect(faceDownLookLabel(exiled(1, 1, 1), viewer(1))).toBe('Only you may look')
    expect(faceDownLookLabel(exiled(1, 2, 1), viewer(1))).toBe('Only Bo may look')
    expect(faceDownLookLabel(exiled(1, null, 1), viewer(1))).toBe('Nobody may look')
    expect(faceDownLookLabel(exiled(1, 9, 1), viewer(1))).toBe('Only another player may look')
    expect(faceDownLookLabel(exiled(1, 2, null), viewer(null))).toBe('Only Bo may look')
  })

  it('offers "Exile face down" from hand, my permanent and my graveyard', () => {
    expect(ids('hand')).toContain('to_exile_face_down')
    expect(ids('battlefield')).toContain('to_exile_face_down')
    expect(ids('graveyard')).toContain('to_exile_face_down')
    expect(ids('exile')).not.toContain('to_exile_face_down')
    expect(ids('battlefield', false)).not.toContain('to_exile_face_down')
  })

  it('offers turning a face-up exiled card of mine face down', () => {
    expect(ids('exile')).toContain('face_down')
    expect(ids('exile', false)).not.toContain('face_down')
  })

  it("labels the looker's marked face as face down and only theirs, a back as a back", () => {
    expect(cardAriaLabel(exiled(1, 1, 1))).toBe('Sol Ring, face down, only you can see it')
    expect(cardAriaLabel(exiled(1, 2, 1))).toBe('Face-down card, face down')
  })
})

describe('cardAriaLabel', () => {
  it('names the card, then the state that matters', () => {
    expect(cardAriaLabel(card())).toBe('Sol Ring')
    expect(cardAriaLabel(card({ tapped: true, counters: { '+1/+1': 2 } }))).toBe(
      'Sol Ring, tapped, 2 +1/+1 counters',
    )
  })

  it('has no name to give for a card this viewer may not identify', () => {
    expect(cardAriaLabel(card({ def: null, face_down: true }))).toBe('Face-down card, face down')
  })
})

describe('counterChips', () => {
  it('drops counters that have been removed back to zero', () => {
    expect(counterChips(card({ counters: { '+1/+1': 0, charge: 3 } }))).toEqual([
      { name: 'charge', value: 3 },
    ])
  })
})

describe('logLine', () => {
  const seats = [
    { id: 1, seat_index: 0, name: 'Ana' },
    { id: 2, seat_index: 1, name: 'Bo' },
  ] as PlaySeatSnapshot[]

  function entry(overrides: Partial<PlayLogEntry>): PlayLogEntry {
    return { id: 1, at: '2026-01-01T00:00:00Z', kind: 'action', seat: 1, text: '…', ...overrides }
  }

  it('shows an action as the server narrated it and punctuates chat as speech', () => {
    expect(logLine(entry({ text: 'Ana drew a card' }), seats)).toBe('Ana drew a card')
    expect(logLine(entry({ kind: 'chat', seat: 2, text: 'nice draw' }), seats)).toBe(
      'Bo: nice draw',
    )
  })

  it('leaves a system line alone, and a seat that has gone unnamed', () => {
    expect(logLine(entry({ kind: 'system', seat: null, text: 'The game began' }), seats)).toBe(
      'The game began',
    )
    expect(logLine(entry({ seat: 99, text: 'conceded' }), seats)).toBe('conceded')
  })
})

describe('zoneLabel and parseCount', () => {
  it('names every zone', () => {
    expect(zoneLabel('command')).toBe('Command zone')
    expect(zoneLabel('library')).toBe('Library')
  })

  it('clamps a prompt answer into range and rejects a non-number', () => {
    expect(parseCount('3', 1, 10)).toBe(3)
    expect(parseCount('99', 1, 10)).toBe(10)
    expect(parseCount('0', 1, 10)).toBe(1)
    expect(parseCount('', 1, 10)).toBeNull()
    expect(parseCount(null, 1, 10)).toBeNull()
  })
})

describe('cardPlacement', () => {
  it('holds an untapped card inside the board by half its width and height', () => {
    // 9.5% wide: half is 4.75cqw across; tall by 85/61 of that, in the same width units.
    const halfH = 4.75 * (85 / 61)
    expect(cardPlacement(0.25, 0.5, false, '9.5%')).toEqual({
      left: 'clamp(4.75cqw, 25%, calc(100% - 4.75cqw))',
      top: `clamp(${halfH}cqw, 50%, calc(100% - ${halfH}cqw))`,
    })
  })

  it('swaps the extents for a tapped (rotated) card', () => {
    const halfH = 6 * (85 / 61)
    expect(cardPlacement(0.1, 0.9, true, '12%')).toEqual({
      left: `clamp(${halfH}cqw, 10%, calc(100% - ${halfH}cqw))`,
      top: 'clamp(6cqw, 90%, calc(100% - 6cqw))',
    })
  })

  it('reads an unparseable width as the default 9.5%', () => {
    expect(cardPlacement(0.5, 0.5, false, 'wide')).toEqual(cardPlacement(0.5, 0.5, false, '9.5%'))
    expect(cardPlacement(0.5, 0.5, false, '0%')).toEqual(cardPlacement(0.5, 0.5, false, '9.5%'))
  })
})
