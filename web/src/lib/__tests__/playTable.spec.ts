import { describe, expect, it } from 'vitest'
import {
  PLAY_DRAG_THRESHOLD,
  PLAY_LIBRARY_COUNT_MAX,
  PLAY_LIBRARY_POSITION_MAX,
  battlefieldLayout,
  boardHost,
  canCopy,
  canPlayBackFace,
  canSideboard,
  cardAriaLabel,
  cardPlacement,
  commanderCastsShown,
  clampFraction,
  counterChips,
  controlReceivers,
  exceedsDragThreshold,
  faceDownLookLabel,
  faceToggleLabel,
  fanLayout,
  isCompanionInCommand,
  lifeSetDelta,
  logLine,
  mayActOn,
  menuActionKey,
  menuActionsFor,
  parseCount,
  parseFromTop,
  parseStrictCount,
  pointToFraction,
  revealedTopLabel,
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
      is_companion: false,
      is_sideboard: false,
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
    shown_to: [],
    commander_casts: 0,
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

  it("draws a card attached to another board's permanent at its own place", () => {
    // My aura on your creature: your creature is laid out on your board, not this one.
    const aura = card({ id: 2, x: 0.9, y: 0.8, attached_to: 7 })
    expect(battlefieldLayout([card({ id: 1 }), aura]).find((i) => i.card.id === 2)).toMatchObject({
      x: 0.9,
      y: 0.8,
      depth: 0,
    })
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
    // Their permanent: take control of it, copy it, or look at it. Nothing else would be
    // accepted.
    expect(ids('battlefield', false)).toEqual(['take_control', 'clone', 'view'])
    expect(ids('graveyard', false)).toEqual(['clone', 'view'])
    // A hand card of theirs reaches me only once revealed or shown to me: a look, nothing more
    // — never a copy (the engine keeps the hand out of `clone_card`). Otherwise it isn't even
    // visible, so there is nothing to offer at all.
    expect(ids('hand', false)).toEqual(['view'])
    expect(ids('hand', false, 'commander', { def: null })).toEqual([])
    // A spectator or an out seat may still look at a hand card it was shown.
    for (const viewer of [null, { id: 1, out: true }]) {
      expect(
        menuActionsFor(card({ owner: 2, controller: 2 }), 'hand', false, 'commander', {
          viewer,
          seats: [],
        }).map((action) => action.id),
      ).toEqual(['view'])
    }
  })

  /** Me (seat 1) and the seats around me, as the menu's context names them. */
  function shareCtx(...others: [number, string][]) {
    return {
      viewer: { id: 1, out: false },
      seats: [
        { id: 1, name: 'Me', out: false },
        ...others.map(([id, name]) => ({ id, name, out: false })),
      ],
    }
  }

  it('offers a hand card "Show to" each other seat, and "Stop showing" where it is shown', () => {
    const ctx = shareCtx([2, 'Bo'], [3, 'Cy'])
    const actions = menuActionsFor(card({ shown_to: [3] }), 'hand', true, 'commander', ctx)
    const share = actions.filter((action) => action.group === 'share')
    expect(share).toEqual([
      { id: 'show_to', label: 'Show to Bo', group: 'share', seat: 2 },
      { id: 'unshow_to', label: 'Stop showing to Cy', group: 'share', seat: 3 },
    ])
    // An out seat still watches the table, so it can still be shown a card.
    const withOut = { ...ctx, seats: ctx.seats.map((seat) => ({ ...seat, out: seat.id === 2 })) }
    expect(
      menuActionsFor(card(), 'hand', true, 'commander', withOut)
        .filter((action) => action.id === 'show_to')
        .map((action) => action.seat),
    ).toEqual([2, 3])
    // Only a hand card can be shown, and never someone else's.
    expect(
      menuActionsFor(card(), 'battlefield', true, 'commander', ctx).some(
        (action) => action.group === 'share',
      ),
    ).toBe(false)
    expect(
      menuActionsFor(card({ owner: 2, controller: 2 }), 'hand', false, 'commander', ctx).map(
        (action) => action.id,
      ),
    ).toEqual(['view'])
    // A spectator or a seat out of the game is offered no show at all (the engine refuses it).
    for (const viewer of [null, { id: 1, out: true }]) {
      expect(
        menuActionsFor(card(), 'hand', true, 'commander', { ...ctx, viewer }).some(
          (action) => action.group === 'share',
        ),
      ).toBe(false)
    }
  })

  it('keys every entry uniquely when a hand card can be shown to several seats', () => {
    const ctx = shareCtx([2, 'Bo'], [3, 'Cy'], [4, 'Di'])
    const actions = menuActionsFor(card({ shown_to: [4] }), 'hand', true, 'commander', ctx)
    const keys = actions.map(menuActionKey)
    expect(new Set(keys).size).toBe(keys.length)
    expect(actions.filter((action) => action.id === 'show_to').map((a) => a.seat)).toEqual([2, 3])
    expect(keys).toEqual(expect.arrayContaining(['show_to@2', 'show_to@3', 'unshow_to@4']))
    // A card from an older server (no `shown_to`) is offered a show to every seat, no crash.
    const old = card() as Partial<PlayCardView>
    delete old.shown_to
    expect(
      menuActionsFor(old as PlayCardView, 'hand', true, 'commander', ctx)
        .filter((action) => action.id === 'show_to')
        .map((action) => action.seat),
    ).toEqual([2, 3, 4])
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

  it('steps loyalty down only while there is some to remove', () => {
    // A counter floors at zero, and the engine refuses a step that changes nothing — so a
    // "Loyalty −1" on a planeswalker with no loyalty counters is a button that can only fail.
    const face = { ...card().def!.faces[0]!, type_line: 'Planeswalker', loyalty: '3' }
    const walker = (counters: Record<string, number>) =>
      menuActionsFor(
        card({ def: { ...card().def!, faces: [face] }, counters }),
        'battlefield',
        true,
        'commander',
      ).map((a) => a.id)
    expect(walker({})).not.toContain('loyalty_down')
    expect(walker({ loyalty: 0 })).not.toContain('loyalty_down')
    expect(walker({ loyalty: 2 })).toContain('loyalty_down')
    expect(walker({})).toContain('loyalty_up')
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
    { id: 1, name: 'Ana', out: false },
    { id: 2, name: 'Bo', out: false },
    { id: 3, name: 'Cy', out: false },
  ]
  const ctx = (seatId: number | null, out = false, seats = SEATS) => ({
    viewer: seatId === null ? null : { id: seatId, out },
    seats,
  })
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
    return menuActionsFor(subject, 'exile', subject.controller === me, format, ctx(me))
  }
  const labels = (actions: ReturnType<typeof menu>) => actions.map((a) => a.label)
  const idsOf = (actions: ReturnType<typeof menu>) => actions.map((a) => a.id)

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
    expect(idsOf(actions)).toEqual([
      'face_up',
      'play',
      'play_face_down',
      'let_look',
      'let_look',
      'let_look',
      'clone',
      'to_hand',
      'to_library_top',
      'to_library_bottom',
      'to_library_nth',
      'to_graveyard',
      'to_command',
      'to_sideboard',
      'view',
    ])
    expect(labels(actions)).toContain('To hand')
    expect(actions.filter((a) => a.id === 'let_look').map((a) => [a.label, a.seat])).toEqual([
      ['Let Bo look', 2],
      ['Let Cy look', 3],
      ['Let nobody look', null],
    ])
  })

  it('never offers transform or give-control, even for a double-faced card', () => {
    const subject = exiled(1, 1, 1)
    const dfc = {
      ...subject,
      def: { ...subject.def!, faces: [...subject.def!.faces, ...subject.def!.faces] },
    }
    const actions = idsOf(menuActionsFor(dfc, 'exile', true, 'commander', ctx(1)))
    expect(actions).not.toContain('transform')
    expect(actions).not.toContain('give_control')
    expect(actions).not.toContain('give_control_pick')
  })

  it('offers playing its back face only to a seat that has its def', () => {
    const back = (subject: PlayCardView): PlayCardView => ({
      ...subject,
      def: subject.def && {
        ...subject.def,
        back_image: true,
        faces: [...subject.def.faces, { ...subject.def.faces[0]!, name: 'Back Side' }],
      },
    })
    const looker = menuActionsFor(back(exiled(1, 1, 1)), 'exile', true, 'commander', ctx(1))
    expect(looker.find((a) => a.id === 'play_back_face')?.label).toBe('Play as Back Side')
    // The owner who may not look holds a back: nothing that would read the card.
    const blind = idsOf(menuActionsFor(back(exiled(1, 2, 1)), 'exile', true, 'commander', ctx(1)))
    expect(blind).not.toContain('play_back_face')
    expect(blind).not.toContain('clone')
  })

  it('lets an owner who may not look act, take the look back, but not view or copy it', () => {
    const actions = menu(1, 2, 1)
    expect(idsOf(actions)).toContain('face_up')
    expect(idsOf(actions)).toContain('to_sideboard')
    expect(idsOf(actions)).not.toContain('view')
    expect(idsOf(actions)).not.toContain('clone')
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

  it('never hands the look to a seat that is out of the game', () => {
    const seats = [SEATS[0]!, { ...SEATS[1]!, out: true }, SEATS[2]!]
    const subject = exiled(1, 1, 1)
    const looks = menuActionsFor(subject, 'exile', true, 'commander', ctx(1, false, seats))
    expect(looks.filter((a) => a.id === 'let_look').map((a) => a.seat)).toEqual([3, null])
  })

  it("words a looker's moves as the owner's zones — that is where they land", () => {
    const actions = menu(2, 1, 1)
    expect(labels(actions)).toEqual(
      expect.arrayContaining([
        'Turn face up',
        'Play',
        'Make a token copy',
        "To owner's hand",
        "To top of owner's library",
        "To bottom of owner's library",
        "Into owner's library, N-th from top…",
        "To owner's graveyard",
        "To owner's command zone",
        'View larger',
      ]),
    )
    // Only a card I own goes into my sideboard (the engine's `may_enter`).
    expect(idsOf(actions)).not.toContain('to_sideboard')
    // The looker can hand it back to the owner, or on, but is not offered itself.
    expect(actions.filter((a) => a.id === 'let_look').map((a) => a.seat)).toEqual([2, 3, null])
  })

  it('offers a third seat and a spectator nothing at all, not even a look', () => {
    expect(menu(2, 3, 1)).toEqual([])
    expect(menu(2, 2, null)).toEqual([])
  })

  it('leaves a looker who is out of the game only the closer look', () => {
    const subject = exiled(2, 1, 1)
    expect(idsOf(menuActionsFor(subject, 'exile', false, 'commander', ctx(1, true)))).toEqual([
      'view',
    ])
    const blind = exiled(1, 2, 1)
    expect(menuActionsFor(blind, 'exile', true, 'commander', ctx(1, true))).toEqual([])
  })

  it('hides the command zone outside Commander here too', () => {
    expect(idsOf(menu(1, 1, 1, 'constructed'))).not.toContain('to_command')
  })

  it('says who may look, from the public visible_to', () => {
    expect(faceDownLookLabel(exiled(1, 1, 1), 1, SEATS)).toBe('Only you may look')
    expect(faceDownLookLabel(exiled(1, 2, 1), 1, SEATS)).toBe('Only Bo may look')
    expect(faceDownLookLabel(exiled(1, null, 1), 1, SEATS)).toBe('Nobody may look')
    expect(faceDownLookLabel(exiled(1, 9, 1), 1, SEATS)).toBe('Only another player may look')
    expect(faceDownLookLabel(exiled(1, 2, null), null, SEATS)).toBe('Only Bo may look')
  })

  it('offers "Exile face down" from hand, my permanent and my graveyard', () => {
    expect(ids('hand')).toContain('to_exile_face_down')
    expect(ids('battlefield')).toContain('to_exile_face_down')
    expect(ids('graveyard')).toContain('to_exile_face_down')
    expect(ids('exile')).not.toContain('to_exile_face_down')
    expect(ids('sideboard')).not.toContain('to_exile_face_down')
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

  // The engine refuses `counter` and `commander_cast` on a face-down exiled card for every
  // seat, its looker included — so no seat is offered either, whatever the card carries.
  const COUNTER_IDS = [
    'plus_one',
    'minus_one',
    'loyalty_up',
    'loyalty_down',
    'counter_custom',
    'counter_up',
    'counter_down',
    'commander_cast',
    'commander_uncast',
  ]
  /** The card at its most tempting: a commander, carrying (stale) counters and casts. */
  function loaded(owner: number, visibleTo: number | null, me: number | null) {
    const subject = exiled(owner, visibleTo, me)
    return {
      ...subject,
      def: subject.def && { ...subject.def, is_commander: true },
      counters: { time: 2 },
      commander_casts: 3,
    }
  }

  it.each([
    ['the owner who may look', 1, 1],
    ['the owner who may not look', 1, 2],
    ['the owner nobody may look at', 1, null],
    ['the looker who is not the owner', 2, 1],
  ])('offers %s no counter and no commander-cast entry', (_who, owner, visibleTo) => {
    const subject = loaded(owner, visibleTo, 1)
    const offered = menuActionsFor(subject, 'exile', owner === 1, 'commander', ctx(1)).map(
      (a) => a.id,
    )
    expect(offered.length).toBeGreaterThan(0)
    for (const id of COUNTER_IDS) expect(offered).not.toContain(id)
  })

  it('shows no counter chip, cast count or tax for it — looker or not', () => {
    for (const subject of [loaded(1, 1, 1), loaded(1, 2, 1), loaded(2, 3, 1)]) {
      expect(counterChips(subject)).toEqual([])
      expect(commanderCastsShown(subject)).toBe(0)
      expect(cardAriaLabel(subject)).not.toMatch(/counter|cast|tax/)
    }
  })

  it('never shows casts on a card this viewer cannot read', () => {
    // A face-down permanent someone else controls: no def, so no commander to tax.
    const morph = card({ face_down: true, def: null, controller: 2, owner: 2, commander_casts: 2 })
    expect(commanderCastsShown(morph)).toBe(0)
    // Its counters stay public on the battlefield.
    expect(counterChips({ ...morph, counters: { '+1/+1': 1 } })).toEqual([
      { name: '+1/+1', value: 1 },
    ])
  })

  it('keys every let_look entry apart', () => {
    const keys = menu(1, 1, 1).map(menuActionKey)
    expect(new Set(keys).size).toBe(keys.length)
  })
})

describe('menuActionsFor, the sideboard and the companion', () => {
  const MOVES = [
    'to_hand',
    'to_library_top',
    'to_library_bottom',
    'to_library_nth',
    'to_graveyard',
    'to_exile',
    // From a graveyard, hand or permanent only (never out of a sideboard — see below).
    'to_exile_face_down',
    'to_command',
    'to_sideboard',
  ]
  const token = () => ({ def: { ...card().def!, is_token: true } })

  it('offers a sideboard card playing it and every way out, and nothing else', () => {
    expect(ids('sideboard', true, 'commander', { zone: 'sideboard' })).toEqual([
      'play',
      'play_face_down',
      'to_hand',
      'to_library_top',
      'to_library_bottom',
      'to_library_nth',
      'to_graveyard',
      'to_exile',
      'to_command',
      'view',
    ])
  })

  it('never offers a sideboard card a verb the engine refuses there', () => {
    // Every other action on a sideboard card is `wrong_zone` server-side: no tap, counter,
    // reveal, attach, flip, face-down toggle or copy — even for a tapped, two-faced card.
    const dfc = { ...card().def!, faces: [card().def!.faces[0]!, card().def!.faces[0]!] }
    const actions = ids('sideboard', true, 'commander', { def: dfc, tapped: true })
    for (const refused of [
      'tap',
      'untap',
      'transform',
      'face_down',
      'face_up',
      'plus_one',
      'counter_custom',
      'reveal',
      'attach',
      'detach',
      'clone',
      'to_sideboard',
    ]) {
      expect(actions).not.toContain(refused)
    }
  })

  it('keeps the command zone out of a sideboard card outside Commander', () => {
    expect(ids('sideboard', true, 'constructed')).not.toContain('to_command')
  })

  it("offers someone else's sideboard nothing (it is never even sent)", () => {
    expect(ids('sideboard', false)).toEqual([])
  })

  it.each(['battlefield', 'hand', 'graveyard', 'exile', 'command'] as const)(
    'offers "to sideboard" from %s only for a card I own that is not a token',
    (zone) => {
      expect(ids(zone)).toContain('to_sideboard')
      // A token would stop existing rather than wait outside the game.
      expect(ids(zone, true, 'commander', token())).not.toContain('to_sideboard')
      // A borrowed permanent I control goes home to its owner, never into my sideboard.
      expect(ids(zone, true, 'commander', { owner: 2, controller: 1 })).not.toContain(
        'to_sideboard',
      )
      expect(ids(zone, false)).not.toContain('to_sideboard')
    },
  )

  it('files "to sideboard" with the other moves, last', () => {
    const actions = menuActionsFor(card(), 'graveyard', true, 'commander')
    const moves = actions.filter((action) => action.group === 'move').map((action) => action.id)
    expect(moves[moves.length - 1]).toBe('to_sideboard')
    expect(moves.every((id) => MOVES.includes(id))).toBe(true)
    expect(actions.find((action) => action.id === 'to_sideboard')?.label).toBe('To sideboard')
  })

  it("answers the engine's sideboard rule in one place", () => {
    expect(canSideboard(card(), 1)).toBe(true)
    expect(canSideboard(card(), 2)).toBe(false)
    expect(canSideboard(card(), null)).toBe(false)
    expect(canSideboard(card(token()), 1)).toBe(false)
  })

  it('treats a companion as an ordinary command-zone card, not a commander', () => {
    const companion = card({
      zone: 'command',
      def: { ...card().def!, name: 'Lurrus', is_companion: true },
    })
    const actions = menuActionsFor(companion, 'command', true, 'commander').map((a) => a.id)
    expect(actions).toEqual(
      expect.arrayContaining(['play', 'to_hand', 'to_graveyard', 'to_exile', 'to_sideboard']),
    )
    // The same menu a commander there gets — less the commander's own cast count (a
    // companion is no commander, so it has no tax to record).
    const commander = card({ zone: 'command', def: { ...card().def!, is_commander: true } })
    expect(actions).toEqual(
      menuActionsFor(commander, 'command', true, 'commander')
        .map((a) => a.id)
        .filter((id) => id !== 'commander_cast' && id !== 'commander_uncast'),
    )
    expect(actions).toContain('counter_custom')
  })

  it('lets a companion go back to the command zone outside Commander, where it lives', () => {
    const companion = { def: { ...card().def!, is_companion: true } }
    expect(ids('battlefield', true, 'constructed', companion)).toContain('to_command')
    expect(ids('hand', true, 'constructed', companion)).toContain('to_command')
    // Any other card still has no business there outside Commander.
    expect(ids('hand', true, 'constructed')).not.toContain('to_command')
  })

  it('marks a companion only while it waits in the command zone', () => {
    const def = { ...card().def!, is_companion: true }
    expect(isCompanionInCommand(card({ zone: 'command', def }))).toBe(true)
    expect(cardAriaLabel(card({ zone: 'command', def }))).toBe('Sol Ring, companion')
    expect(isCompanionInCommand(card({ zone: 'hand', def }))).toBe(false)
    expect(isCompanionInCommand(card({ zone: 'command' }))).toBe(false)
  })
})

describe('the copy / give-control / back-face rules', () => {
  const ME = { id: 1, name: 'Ana', out: false }
  const BO = { id: 2, name: 'Bo', out: false }
  const CY = { id: 3, name: 'Cy', out: false }
  const OUT = { id: 4, name: 'Di', out: true }
  const ctx = (seats = [ME, BO], viewer: typeof ME | null = ME) => ({ viewer, seats })
  const menu = (overrides: Partial<PlayCardView>, zone: PlayZone, mine: boolean, context = ctx()) =>
    menuActionsFor(card(overrides), zone, mine, 'commander', context)
  const face = (name: string, type: string) => ({
    name,
    mana_cost: null,
    type_line: type,
    oracle_text: null,
    power: null,
    toughness: null,
    loyalty: null,
  })
  // A modal DFC: two faces, two pictures.
  const mdfc = {
    ...card().def!,
    name: 'Valki, God of Lies',
    faces: [
      face('Valki, God of Lies', 'Creature'),
      face('Tibalt, Cosmic Impostor', 'Planeswalker'),
    ],
    back_image: true,
  }
  // A split card: two faces, one picture.
  const split = {
    ...card().def!,
    name: 'Fire // Ice',
    faces: [face('Fire', 'Instant'), face('Ice', 'Instant')],
    back_image: false,
  }

  describe('canCopy', () => {
    it('copies anything the view lets me read in a public zone, mine or theirs', () => {
      for (const zone of ['battlefield', 'graveyard', 'exile', 'command'] as const) {
        expect(canCopy(card({ zone }), ME)).toBe(true)
        expect(canCopy(card({ zone, owner: 2, controller: 2 }), ME)).toBe(true)
      }
    })

    it('never copies out of a hand or a library', () => {
      expect(canCopy(card({ zone: 'hand' }), ME)).toBe(false)
      expect(canCopy(card({ zone: 'hand', revealed: true, owner: 2, controller: 2 }), ME)).toBe(
        false,
      )
      expect(canCopy(card({ zone: 'library' }), ME)).toBe(false)
    })

    it('never copies out of my sideboard: it is not a public zone', () => {
      // The engine refuses my own sideboard card `wrong_zone` (another seat's is never sent).
      expect(canCopy(card({ zone: 'sideboard' }), ME)).toBe(false)
    })

    it('never copies their face-down permanent: the view gave me no def to copy', () => {
      expect(canCopy(card({ def: null, face_down: true, owner: 2, controller: 2 }), ME)).toBe(false)
      // My own face-down permanent I can read — the engine copies it face down.
      expect(canCopy(card({ face_down: true }), ME)).toBe(true)
    })

    it('offers nothing to a spectator or a seat out of the game', () => {
      expect(canCopy(card(), null)).toBe(false)
      expect(canCopy(card(), { out: true })).toBe(false)
    })
  })

  describe('controlReceivers', () => {
    it('lists every other seat still in the game, for a permanent I control', () => {
      expect(controlReceivers(card(), ME, [ME, BO, CY, OUT]).map((s) => s.id)).toEqual([2, 3])
    })

    it('is empty off the battlefield, for a card I do not control, or with nobody left', () => {
      expect(controlReceivers(card({ zone: 'graveyard' }), ME, [ME, BO])).toEqual([])
      expect(controlReceivers(card({ zone: 'sideboard' }), ME, [ME, BO])).toEqual([])
      expect(controlReceivers(card({ controller: 2 }), ME, [ME, BO])).toEqual([])
      expect(controlReceivers(card(), ME, [ME, OUT])).toEqual([])
      expect(controlReceivers(card(), null, [ME, BO])).toEqual([])
      expect(controlReceivers(card(), { ...ME, out: true }, [ME, BO])).toEqual([])
    })
  })

  describe('canPlayBackFace / faceToggleLabel', () => {
    it('plays the back of a true double-faced card only', () => {
      expect(canPlayBackFace(card({ def: mdfc }))).toBe(true)
      expect(canPlayBackFace(card({ def: split }))).toBe(false)
      expect(canPlayBackFace(card())).toBe(false)
      expect(canPlayBackFace(card({ def: null }))).toBe(false)
    })

    it('calls turning a one-picture card over what it is', () => {
      expect(faceToggleLabel(card({ def: mdfc }))).toBe('Transform')
      expect(faceToggleLabel(card({ def: split }))).toBe('Switch half')
    })
  })

  describe('in the menu', () => {
    const label = (actions: ReturnType<typeof menu>, id: string) =>
      actions.find((action) => action.id === id)?.label

    it('offers a token copy on my battlefield and in each of my public piles', () => {
      for (const zone of ['battlefield', 'graveyard', 'exile', 'command'] as const) {
        expect(label(menu({ zone }, zone, true), 'clone')).toBe('Make a token copy')
      }
      expect(menu({ zone: 'hand' }, 'hand', true).map((a) => a.id)).not.toContain('clone')
    })

    it('offers a token copy of their permanent and of their piles, never of a hidden card', () => {
      const theirs = { owner: 2, controller: 2 }
      expect(menu(theirs, 'battlefield', false).map((a) => a.id)).toEqual([
        'take_control',
        'clone',
        'view',
      ])
      for (const zone of ['graveyard', 'exile', 'command'] as const) {
        expect(menu({ ...theirs, zone }, zone, false).map((a) => a.id)).toEqual(['clone', 'view'])
      }
      const hidden = { ...theirs, def: null, face_down: true }
      expect(menu(hidden, 'battlefield', false).map((a) => a.id)).toEqual(['take_control', 'view'])
      // A hand card they revealed (or showed me) is readable, but the hand is out of the copy:
      // only a closer look.
      for (const shown of [{ revealed: true }, { shown_to: [ME.id] }]) {
        expect(menu({ ...theirs, zone: 'hand', ...shown }, 'hand', false).map((a) => a.id)).toEqual(
          ['view'],
        )
      }
      expect(menu({ ...theirs, zone: 'hand', def: null }, 'hand', false)).toEqual([])
    })

    it('gives a spectator, and a seat out of the game, only a closer look', () => {
      expect(menu({ owner: 2, controller: 2 }, 'battlefield', false, ctx([ME, BO], null))).toEqual([
        { id: 'view', label: 'View larger', group: 'view' },
      ])
      const out = { ...ME, out: true }
      expect(menu({}, 'battlefield', true, ctx([out, BO], out)).map((a) => a.id)).toEqual(['view'])
    })

    it('names the one receiver, and picks among several', () => {
      expect(label(menu({}, 'battlefield', true, ctx([ME, BO, OUT])), 'give_control')).toBe(
        'Give control to Bo',
      )
      const many = menu({}, 'battlefield', true, ctx([ME, BO, CY]))
      expect(many.map((a) => a.id)).not.toContain('give_control')
      expect(label(many, 'give_control_pick')).toBe('Give control to…')
      const alone = menu({}, 'battlefield', true, ctx([ME, OUT])).map((a) => a.id)
      expect(alone).not.toContain('give_control')
      expect(alone).not.toContain('give_control_pick')
      // Only for a permanent: nothing gives control of a card in a graveyard.
      expect(menu({ zone: 'graveyard' }, 'graveyard', true).map((a) => a.id)).not.toContain(
        'give_control',
      )
    })

    it('plays a double-faced card as its back face from hand, by name', () => {
      const hand = menu({ zone: 'hand', def: mdfc }, 'hand', true)
      expect(label(hand, 'play_back_face')).toBe('Play as Tibalt, Cosmic Impostor')
      expect(label(hand, 'transform')).toBe('Transform')
    })

    it('casts a double-faced commander as its back face, and plays one from a graveyard', () => {
      const command = menu({ zone: 'command', def: mdfc }, 'command', true)
      expect(label(command, 'play_back_face')).toBe('Cast as Tibalt, Cosmic Impostor')
      const yard = menu({ zone: 'graveyard', def: mdfc }, 'graveyard', true)
      expect(label(yard, 'play_back_face')).toBe('Play as Tibalt, Cosmic Impostor')
      // Not somebody else's pile: the engine moves only the actor's own cards.
      expect(
        menu({ zone: 'graveyard', def: mdfc }, 'graveyard', false).map((a) => a.id),
      ).not.toContain('play_back_face')
    })

    it('plays a double-faced sideboard card as its back face, and offers nothing else new', () => {
      // The engine takes `move_card` with `face` from a sideboard exactly as from a hand.
      const sideboard = menu({ zone: 'sideboard', def: mdfc }, 'sideboard', true)
      expect(label(sideboard, 'play_back_face')).toBe('Play as Tibalt, Cosmic Impostor')
      const ids = sideboard.map((a) => a.id)
      for (const refused of ['clone', 'give_control', 'give_control_pick', 'transform']) {
        expect(ids).not.toContain(refused)
      }
      // Several receivers at the table change nothing: a sideboard card is no permanent.
      const many = menu({ zone: 'sideboard', def: mdfc }, 'sideboard', true, ctx([ME, BO, CY]))
      expect(many.map((a) => a.id)).not.toContain('give_control_pick')
    })

    it('never offers "to sideboard" for anything the token dialog or a copy made', () => {
      // Emblems, dungeons, helper cards and "any card" copies are all `create_token` tokens,
      // and a `clone_card` copy is one too: the engine answers each `not_sideboardable`.
      const emblem = {
        ...card().def!,
        name: 'Emblem — Ajani',
        faces: [face('Emblem — Ajani', 'Emblem — Ajani')],
        is_token: true,
      }
      const monarch = { ...emblem, name: 'The Monarch', faces: [face('The Monarch', 'Card')] }
      const copy = { ...mdfc, is_token: true }
      for (const def of [emblem, monarch, copy]) {
        expect(canSideboard(card({ def }), ME.id)).toBe(false)
        expect(menu({ def }, 'battlefield', true).map((a) => a.id)).not.toContain('to_sideboard')
      }
    })

    it('never plays a split card "as its back face", and calls its toggle a switch', () => {
      const hand = menu({ zone: 'hand', def: split }, 'hand', true)
      expect(hand.map((a) => a.id)).not.toContain('play_back_face')
      expect(label(hand, 'transform')).toBe('Switch half')
      expect(label(menu({ def: split }, 'battlefield', true), 'transform')).toBe('Switch half')
    })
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
    expect(zoneLabel('sideboard')).toBe('Sideboard')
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

describe('library bounds and positions', () => {
  it("bounds every library count prompt by the engine's MAX_DRAW and positions by its deck cap", () => {
    // One number for look, mill, exile and reveal: `api/src/play/types.rs` `MAX_DRAW`.
    expect(PLAY_LIBRARY_COUNT_MAX).toBe(30)
    expect(PLAY_LIBRARY_POSITION_MAX).toBe(400)
  })

  it('reads an N-th-from-the-top answer strictly, 1-based', () => {
    expect(parseFromTop('1')).toBe(1)
    expect(parseFromTop(' 7 ')).toBe(7)
    expect(parseFromTop('3rd')).toBe(3)
    expect(parseFromTop('400')).toBe(400)
    // A position is not a count: nothing is clamped into range, a bad answer is no answer.
    expect(parseFromTop('0')).toBeNull()
    expect(parseFromTop('401')).toBeNull()
    expect(parseFromTop('-2')).toBeNull()
    expect(parseFromTop('2.5')).toBeNull()
    expect(parseFromTop('seven')).toBeNull()
    expect(parseFromTop('')).toBeNull()
    expect(parseFromTop(null)).toBeNull()
  })

  it('reads a public library count strictly: 1 to 30, never clamped', () => {
    // The library prompt's own bounds (`usePlayLibrary` asks `askStrictCount` with these).
    const libraryCount = (raw: string | null) => parseStrictCount(raw, 1, PLAY_LIBRARY_COUNT_MAX)
    expect(libraryCount('1')).toBe(1)
    expect(libraryCount(' 3 ')).toBe(3)
    expect(libraryCount('30')).toBe(PLAY_LIBRARY_COUNT_MAX)
    // Mill / exile / reveal move cards in front of the table: a bad answer moves nothing.
    expect(libraryCount('0')).toBeNull()
    expect(libraryCount('-2')).toBeNull()
    expect(libraryCount('31')).toBeNull()
    expect(libraryCount('50')).toBeNull()
    expect(libraryCount('2.5')).toBeNull()
    expect(libraryCount('3rd')).toBeNull()
    expect(libraryCount('lots')).toBeNull()
    expect(libraryCount('')).toBeNull()
    expect(libraryCount(null)).toBeNull()
  })

  it('names what a library is showing on top', () => {
    const ponder = card({ id: 1, zone: 'library', revealed: true })
    expect(revealedTopLabel([])).toBe('')
    expect(revealedTopLabel([ponder])).toBe('top card revealed: Sol Ring')
    expect(revealedTopLabel([ponder, { ...ponder, id: 2 }])).toBe(
      'top 2 revealed: Sol Ring, Sol Ring',
    )
  })

  it('offers N-th from the top wherever top and bottom of the library are offered', () => {
    for (const zone of ['battlefield', 'hand', 'graveyard', 'exile', 'command'] as PlayZone[]) {
      const actions = ids(zone)
      expect(actions).toContain('to_library_top')
      expect(actions).toContain('to_library_nth')
    }
    // The sideboard offers top and bottom of the library, so N-th too (a plain `move_card`).
    const fromSideboard = ids('sideboard', true, 'commander', { zone: 'sideboard' })
    expect(fromSideboard).toContain('to_library_top')
    expect(fromSideboard).toContain('to_library_nth')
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

describe('menuActionsFor — counters off the battlefield and commander casts', () => {
  const PUBLIC: PlayZone[] = ['battlefield', 'graveyard', 'exile', 'command']

  function entries(zone: PlayZone, mine: boolean, overrides: Partial<PlayCardView> = {}) {
    return menuActionsFor(card({ zone, ...overrides }), zone, mine, 'commander')
  }

  function counterEntries(zone: PlayZone, mine: boolean, overrides: Partial<PlayCardView> = {}) {
    return entries(zone, mine, overrides)
      .filter((a) => ['counter_up', 'counter_down', 'counter_custom'].includes(a.id))
      .map((a) => menuActionKey(a))
  }

  it('offers the owner "add a counter" in every public zone, and never in the hand', () => {
    for (const zone of PUBLIC) expect(counterEntries(zone, true)).toEqual(['counter_custom'])
    expect(counterEntries('hand', true)).toEqual([])
  })

  it('never offers a counter or a cast in the sideboard; a companion counts like the command zone', () => {
    // The sideboard is hidden (the engine answers `wrong_zone`): nothing to count there, even
    // on a commander parked in it with casts recorded.
    expect(counterEntries('sideboard', true)).toEqual([])
    const parked = { def: { ...card().def!, is_commander: true }, commander_casts: 2 }
    const ids = entries('sideboard', true, parked).map((a) => a.id)
    expect(
      ids.some(
        (id) => ['commander_cast', 'commander_uncast'].includes(id) || id.startsWith('counter'),
      ),
    ).toBe(false)
    // A companion is an ordinary public command-zone card: counters, but no commander cast.
    const companion = { def: { ...card().def!, is_companion: true } }
    expect(counterEntries('command', true, companion)).toEqual(['counter_custom'])
    expect(entries('command', true, companion).some((a) => a.id === 'commander_cast')).toBe(false)
  })

  it('never offers a counter or a cast on a library card, a revealed top included', () => {
    // A shown library top is readable by everyone, but the engine answers `wrong_zone` to a
    // counter or a commander cast on it (owner and opponent alike): nothing to offer.
    const shownCommander = {
      zone: 'library' as const,
      revealed: true,
      def: { ...card().def!, is_commander: true },
      commander_casts: 2,
    }
    for (const mine of [true, false]) {
      expect(counterEntries('library', mine, shownCommander)).toEqual([])
      const ids = entries('library', mine, shownCommander).map((a) => a.id)
      expect(ids.some((id) => id.startsWith('counter') || id.startsWith('commander_'))).toBe(false)
    }
  })

  it('offers someone else nothing to change about a counter, anywhere', () => {
    for (const zone of [...PUBLIC, 'hand' as const]) {
      expect(counterEntries(zone, false, { counters: { time: 3 } })).toEqual([])
    }
  })

  it('offers a −1 (and a +1) for every counter already on the card, in exile too', () => {
    expect(counterEntries('exile', true, { counters: { time: 3, charge: 1 } })).toEqual([
      'counter_up:charge',
      'counter_down:charge',
      'counter_up:time',
      'counter_down:time',
      'counter_custom',
    ])
    const down = entries('graveyard', true, { counters: { charge: 2 } }).find(
      (a) => a.id === 'counter_down',
    )
    expect(down).toMatchObject({ label: 'Remove a charge counter', counter: 'charge' })
  })

  it('offers no new counter name on a card carrying twelve; the ones it carries still step', () => {
    const counters = Object.fromEntries(Array.from({ length: 12 }, (_, i) => [`c${i}`, 1]))
    const full = counterEntries('graveyard', true, { counters })
    expect(full).not.toContain('counter_custom')
    expect(full).toContain('counter_up:c0')
    expect(full).toContain('counter_down:c0')
    // On the battlefield the fixed steps go too, unless the card already carries that name.
    const base = card().def!
    const def = { ...base, faces: [{ ...base.faces[0]!, loyalty: '3' }] }
    const ids = (on: Record<string, number>) =>
      entries('battlefield', true, { counters: on, def }).map((a) => a.id)
    const atCap = ids(counters)
    for (const id of ['plus_one', 'minus_one', 'loyalty_up']) expect(atCap).not.toContain(id)
    const nine = Object.fromEntries(Array.from({ length: 9 }, (_, i) => [`c${i}`, 1]))
    const carrying = ids({ ...nine, '+1/+1': 1, '-1/-1': 1, loyalty: 3 })
    for (const id of ['plus_one', 'minus_one', 'loyalty_up', 'loyalty_down']) {
      expect(carrying).toContain(id)
    }
    expect(carrying).not.toContain('counter_custom')
  })

  it('never offers a − for a counter that is not there (the engine refuses a no-op)', () => {
    const ids = entries('exile', true, { counters: { time: 0 } }).map((a) => a.id)
    expect(ids).not.toContain('counter_down')
    expect(ids).not.toContain('counter_up')
  })

  it('does not double the battlefield’s own +1/+1 entry, but does offer its removal', () => {
    const keys = counterEntries('battlefield', true, { counters: { '+1/+1': 2 } })
    expect(keys).toContain('counter_down:+1/+1')
    expect(keys).not.toContain('counter_up:+1/+1')
  })

  it('offers "Loyalty −1" only while the planeswalker has loyalty to lose', () => {
    const planeswalker = {
      def: {
        ...card().def!,
        faces: [{ ...card().def!.faces[0]!, type_line: 'Planeswalker', loyalty: '3' }],
      },
    }
    expect(entries('battlefield', true, planeswalker).map((a) => a.id)).not.toContain(
      'loyalty_down',
    )
    const keys = entries('battlefield', true, { ...planeswalker, counters: { loyalty: 3 } }).map(
      (a) => menuActionKey(a),
    )
    expect(keys).toContain('loyalty_down')
    // Loyalty already has its own two entries — no per-counter duplicate of either.
    expect(keys).not.toContain('counter_down:loyalty')
    expect(keys).not.toContain('counter_up:loyalty')
  })

  const commander = { def: { ...card().def!, is_commander: true } }

  function castIds(zone: PlayZone, mine: boolean, overrides: Partial<PlayCardView> = {}) {
    return entries(zone, mine, overrides)
      .map((a) => a.id)
      .filter((id) => id === 'commander_cast' || id === 'commander_uncast')
  }

  it('offers the owner’s face-up commander a recorded cast in every public zone', () => {
    for (const zone of PUBLIC) expect(castIds(zone, true, commander)).toEqual(['commander_cast'])
    expect(castIds('command', true, { ...commander, commander_casts: 2 })).toEqual([
      'commander_cast',
      'commander_uncast',
    ])
  })

  it('offers no cast entries off a commander, face down, in hand, or to anyone else', () => {
    expect(castIds('command', true)).toEqual([])
    expect(castIds('battlefield', true, { ...commander, face_down: true })).toEqual([])
    expect(castIds('hand', true, commander)).toEqual([])
    expect(castIds('command', false, commander)).toEqual([])
    // A commander I control but someone else owns: the engine checks the owner.
    expect(castIds('battlefield', true, { ...commander, owner: 2, controller: 1 })).toEqual([])
  })

  it('gives every per-counter entry its own key', () => {
    const keys = entries('exile', true, { counters: { a: 1, b: 1 } }).map(menuActionKey)
    expect(new Set(keys).size).toBe(keys.length)
  })
})

describe('cardAriaLabel — commander tax', () => {
  it('says how often a commander was cast and the tax it carries', () => {
    expect(cardAriaLabel(card({ commander_casts: 2 }))).toBe(
      'Sol Ring, cast 2 times, commander tax 4',
    )
  })
})

describe('lifeSetDelta', () => {
  // The wire has no "set life", only one bounded step; the Set box has to turn a typed total
  // into a step the engine accepts, or say why it can't — never send one it will refuse.
  it('turns a total into the delta that reaches it', () => {
    expect(lifeSetDelta('43', 40)).toEqual({ delta: 3 })
    expect(lifeSetDelta(' 12 ', 40)).toEqual({ delta: -28 })
    expect(lifeSetDelta('-5', 0)).toEqual({ delta: -5 })
    expect(lifeSetDelta('−5', 0)).toEqual({ delta: -5 })
  })

  it('sends nothing for an empty box or the total it already is', () => {
    expect(lifeSetDelta('', 40)).toBeNull()
    expect(lifeSetDelta('40', 40)).toBeNull()
  })

  it("refuses a step bigger than the engine's bound", () => {
    expect(lifeSetDelta('1040', 40)).toEqual({ delta: 1000 })
    expect(lifeSetDelta('1041', 40)).toHaveProperty('error')
    expect(lifeSetDelta('-961', 40)).toHaveProperty('error')
  })

  it("refuses a total outside the engine's range, and anything that isn't a number", () => {
    expect(lifeSetDelta('10000', 9500)).toHaveProperty('error')
    expect(lifeSetDelta('-1000', -500)).toHaveProperty('error')
    expect(lifeSetDelta('4o', 40)).toHaveProperty('error')
    expect(lifeSetDelta('4.5', 40)).toHaveProperty('error')
  })
})

describe('boardHost', () => {
  const host = card({ id: 1, controller: 1 })
  const lookup = (cards: ReturnType<typeof card>[]) => (id: number) =>
    cards.find((c) => c.id === id)

  it('finds a host on the battlefield under the same controller', () => {
    const aura = card({ id: 2, attached_to: 1 })
    expect(boardHost(aura, lookup([host, aura]))).toBe(host)
  })

  it("is nothing for a free card, another seat's host, or a host that left", () => {
    const aura = card({ id: 2, attached_to: 1 })
    expect(boardHost(card({ id: 3 }), lookup([host]))).toBeUndefined()
    expect(boardHost(aura, lookup([{ ...host, controller: 2 }]))).toBeUndefined()
    expect(boardHost(aura, lookup([{ ...host, zone: 'graveyard' }]))).toBeUndefined()
    expect(boardHost(aura, lookup([]))).toBeUndefined()
    expect(boardHost({ ...aura, zone: 'graveyard' }, lookup([host]))).toBeUndefined()
  })
})
