import type {
  PlayAction,
  PlayCardView,
  PlayLogEntry,
  PlayRandomHandOutcome,
  PlaySeatSnapshot,
  PlayZone,
} from '@/lib/api/play'
import { seatColor as chartSeatColor } from '@/lib/lifeSeries'
import { shareTargets, shownTo } from '@/lib/playTableHand'
import { canAddCardCounter } from '@/lib/playCounters'

/**
 * The play table's pure maths and vocabulary — everything the table needs to decide that has
 * no DOM, no store and no socket in it.
 *
 * The table is the one surface in the app built out of pointer gestures rather than forms, so
 * the parts that are easy to get subtly wrong live here instead of inside a component: where a
 * pointer lands on the battlefield, when a press becomes a drag, how a hand of nineteen cards
 * fans into six inches of phone, and — the big one — **which menu entries a card is even
 * allowed to offer**. That last one is a matrix (seven zones × mine/theirs × two formats) that
 * would otherwise be a thicket of `v-if`s nobody could read or test; as a list of descriptors
 * it is a table you can assert against.
 *
 * Nothing here sends an action. `menuActionsFor` says *what may be offered*; the component
 * maps the chosen id onto a `PlayAction`. The engine (the server) validates everything again
 * anyway — this is about not offering a player a button that can only fail.
 */

/** A pointer position resolved to the battlefield's own 0..1 coordinate space. */
export interface PlayPoint {
  x: number
  y: number
}

/** The slice of a `DOMRect` the coordinate maths needs (so tests need no layout). */
export interface PlayRect {
  left: number
  top: number
  width: number
  height: number
}

/** Clamp to the 0..1 fraction the wire contract stores positions in. */
export function clampFraction(value: number): number {
  if (!Number.isFinite(value)) return 0
  if (value < 0) return 0
  if (value > 1) return 1
  return value
}

/**
 * Where a pointer sits inside a battlefield, as the 0..1 fractions `set_position` carries.
 *
 * Fractions, not pixels, because the same board is read by everyone: an opponent renders my
 * battlefield at a third of the size in their strip, and a phone renders it at a quarter of
 * the desktop width. A zero-area rect (a board that hasn't laid out yet) answers the centre
 * rather than dividing by zero.
 */
export function pointToFraction(rect: PlayRect, clientX: number, clientY: number): PlayPoint {
  if (rect.width <= 0 || rect.height <= 0) return { x: 0.5, y: 0.5 }
  return {
    x: clampFraction((clientX - rect.left) / rect.width),
    y: clampFraction((clientY - rect.top) / rect.height),
  }
}

/**
 * How far a pointer must travel before a press counts as a drag rather than a click.
 *
 * A card's click (tap/untap) and its drag (move) start with the same gesture, and a finger
 * never presses perfectly still — without a threshold every tap on a touchscreen would also
 * nudge the card a pixel and write a `set_position`.
 */
export const PLAY_DRAG_THRESHOLD = 6

/** Whether a pointer has moved far enough from its origin to be a drag. */
export function exceedsDragThreshold(dx: number, dy: number, threshold = PLAY_DRAG_THRESHOLD) {
  return Math.hypot(dx, dy) >= threshold
}

/**
 * The point a drop resolves to before my battlefield has mounted (no element to measure). A
 * play *without* a point sends no position at all — the server picks the slot.
 */
export const PLAY_DEFAULT_DROP: PlayPoint = { x: 0.5, y: 0.5 }

/** How the hand lays its cards out at a given width. */
export interface PlayFan {
  /** Distance between adjacent card left edges. */
  step: number
  /** Total width the laid-out hand occupies. */
  width: number
  /** Whether cards had to overlap to fit (they fan rather than sit in a row). */
  overlapped: boolean
}

/** Cards never slide further under each other than this — the name must stay readable. */
const MIN_FAN_STEP_RATIO = 0.22

/**
 * Lay a hand out in `width` pixels.
 *
 * Up to the point where they fit, cards sit side by side with a small gap. Past it they
 * overlap by exactly as much as is needed, down to a floor of ~22% of a card's width — below
 * that a fan stops being a hand and becomes a stack, so the row scrolls instead.
 */
export function fanLayout(count: number, width: number, cardWidth: number): PlayFan {
  if (count <= 0 || cardWidth <= 0) return { step: 0, width: 0, overlapped: false }
  const gap = Math.round(cardWidth * 0.08)
  const loose = cardWidth + gap
  if (count === 1) return { step: loose, width: cardWidth, overlapped: false }
  if (loose * (count - 1) + cardWidth <= width) {
    return { step: loose, width: loose * (count - 1) + cardWidth, overlapped: false }
  }
  const needed = (width - cardWidth) / (count - 1)
  const step = Math.max(cardWidth * MIN_FAN_STEP_RATIO, needed)
  return { step, width: step * (count - 1) + cardWidth, overlapped: true }
}

/** What a zone is called in a label, a log line or a menu entry. */
export function zoneLabel(zone: PlayZone): string {
  switch (zone) {
    case 'library':
      return 'Library'
    case 'hand':
      return 'Hand'
    case 'battlefield':
      return 'Battlefield'
    case 'graveyard':
      return 'Graveyard'
    case 'exile':
      return 'Exile'
    case 'command':
      return 'Command zone'
    case 'sideboard':
      return 'Sideboard'
  }
}

/**
 * A seat's colour, by its index at the table.
 *
 * Deliberately the life counter's `seatColor` rather than a second list: the chart palette is
 * CVD-validated **in token order** (docs/design-system.md), so a play table that picked its own
 * order would quietly re-create the adjacent-hue clashes that validation ruled out. One seam,
 * one order.
 */
export function seatColor(index: number): string {
  return chartSeatColor(index)
}

/** One card on a battlefield, with its attachments resolved into a paint order. */
export interface PlayBattlefieldItem {
  card: PlayCardView
  /** 0..1 fractions, already offset for an attachment. */
  x: number
  y: number
  /** Attachment depth order: higher is nearer the top of an attachment pile (the DOM order). */
  z: number
  /**
   * The painted `z-index`: {@link z} first (a host above what is attached to it), then `y`, so
   * where the server's rows overlap a lower card covers the *bottom* of the one above and every
   * title bar stays readable. Folded into the z-index rather than the DOM order on purpose: a
   * drag streams `set_position`, and re-ordering keyed nodes mid-gesture can drop the pointer
   * capture.
   */
  zIndex: number
  /** How deep in an attachment chain this card is (0 = a free permanent). */
  depth: number
}

/** How far an attached card peeks out from under the card it is attached to. */
const ATTACH_OFFSET_X = 0.012
const ATTACH_OFFSET_Y = 0.03
/** A chain deeper than this is almost certainly a cycle; stop following it. */
const MAX_ATTACH_DEPTH = 6

/**
 * The permanent a card is drawn under, if it is drawn under one at all.
 *
 * Each seat's board is laid out on its own (a seat's battlefield is what that seat controls),
 * so an attached card sits at its host's position only when the host is on the battlefield
 * under the **same** controller — my aura on your creature, or one whose host changed hands
 * or left, is drawn at its own `x`/`y`. {@link battlefieldLayout} follows its chain through
 * this, and the drag machine asks it whether a `set_position` would show anywhere, so the two
 * can't disagree about which cards are pinned to a host.
 */
export function boardHost(
  card: PlayCardView,
  lookup: (id: number) => PlayCardView | undefined,
): PlayCardView | undefined {
  if (card.zone !== 'battlefield' || card.attached_to === null) return undefined
  const host = lookup(card.attached_to)
  if (!host || host.zone !== 'battlefield' || host.controller !== card.controller) return undefined
  return host
}

/**
 * Resolve a battlefield's cards into positions and a paint order.
 *
 * An attached card (an aura, an equipment, a "goes under this" token) takes its **host's**
 * position, offset by a sliver, and paints *below* it — which is how the same thing is shown
 * on a real table: the enchanted creature is on top and readable, and the count of things
 * stuck to it is legible from the fanned edges. Attachments are followed transitively and
 * defensively: the server has no cycle check (nothing here is rules-enforced), so a chain that
 * loops back on itself is cut at {@link MAX_ATTACH_DEPTH} rather than hanging the renderer.
 */
export function battlefieldLayout(cards: PlayCardView[]): PlayBattlefieldItem[] {
  const byId = new Map(cards.map((card) => [card.id, card]))
  const onBoard = (id: number) => byId.get(id)
  const items = cards.map((card) => {
    let x = card.x
    let y = card.y
    let depth = 0
    let host = boardHost(card, onBoard)
    const seen = new Set<number>([card.id])
    while (host && depth < MAX_ATTACH_DEPTH && !seen.has(host.id)) {
      seen.add(host.id)
      depth += 1
      x = host.x + ATTACH_OFFSET_X * depth
      y = host.y + ATTACH_OFFSET_Y * depth
      host = boardHost(host, onBoard)
    }
    const z = MAX_ATTACH_DEPTH + 1 - depth
    const fy = clampFraction(y)
    return { card, x: clampFraction(x), y: fy, z, zIndex: z * 1000 + Math.round(fy * 999), depth }
  })
  // Deepest first (a stable sort, so equal depths keep the store's order — nothing moves in
  // the DOM while a card is dragged); the y order lives in `zIndex`.
  return items.sort((a, b) => a.z - b.z)
}

/** A card's height over its width (`PlayCard`'s `aspect-[61/85]`). */
export const PLAY_CARD_ASPECT = 85 / 61

/**
 * Where a battlefield card is drawn, as CSS `left` / `top`: its centre (`x`/`y` fractions),
 * held far enough in that the card's box — rotated, when tapped — never pokes out of the
 * board's `overflow-hidden` edge. Render-only: the wire's `x`/`y` (and every drop) are
 * untouched; a narrow or short board just draws an edge card flush with the edge instead of
 * cut off. The box is measured in container-query units of the board (`cqw`, the board is a
 * size container), since a card's width is a share of the board's width (`cardWidth`, e.g.
 * `'9.5%'`; anything unreadable counts as 9.5%) and its height follows from the 61:85 aspect.
 */
export function cardPlacement(
  x: number,
  y: number,
  tapped: boolean,
  cardWidth: string,
): { left: string; top: string } {
  const [alongX, alongY] = cardHalfExtentCqw(tapped, cardWidth)
  return {
    left: `clamp(${alongX}cqw, ${x * 100}%, calc(100% - ${alongX}cqw))`,
    top: `clamp(${alongY}cqw, ${y * 100}%, calc(100% - ${alongY}cqw))`,
  }
}

/**
 * Half a battlefield card's drawn box along the board's x and y axes, in `cqw` (hundredths of
 * the board's width) — the one measure {@link cardPlacement} insets by and {@link drawnCardBox}
 * hit-tests against, so what is drawn and what is hit cannot drift apart.
 */
function cardHalfExtentCqw(tapped: boolean, cardWidth: string): [number, number] {
  const parsed = Number.parseFloat(cardWidth)
  const widthPct = Number.isFinite(parsed) && parsed > 0 ? parsed : 9.5
  const halfW = widthPct / 2
  const halfH = halfW * PLAY_CARD_ASPECT
  return tapped ? [halfH, halfW] : [halfW, halfH]
}

/**
 * Where a battlefield card is actually **drawn**, in board fractions: its centre after the
 * same edge inset as {@link cardPlacement} (a card at `x = 0` is drawn flush with the edge,
 * not half off it) and its half extents, for a board of the given pixel size. CSS `clamp`
 * lets the minimum win when the bounds cross, and so does this.
 */
export function drawnCardBox(
  x: number,
  y: number,
  tapped: boolean,
  cardWidth: string,
  board: Pick<PlayRect, 'width' | 'height'>,
): { x: number; y: number; halfW: number; halfH: number } {
  const [alongX, alongY] = cardHalfExtentCqw(tapped, cardWidth)
  // `cqw` is a share of the width; along y it is converted to a share of the height.
  const toHeight = board.height > 0 && board.width > 0 ? board.width / board.height : 1
  const halfW = alongX / 100
  const halfH = (alongY / 100) * toHeight
  const clampTo = (value: number, half: number) => Math.max(half, Math.min(value, 1 - half))
  return { x: clampTo(x, halfW), y: clampTo(y, halfH), halfW, halfH }
}

/** Every menu entry the table can offer. The component maps these onto `PlayAction`s. */
export type PlayMenuActionId =
  | 'tap'
  | 'untap'
  | 'transform'
  | 'face_down'
  | 'face_up'
  | 'plus_one'
  | 'minus_one'
  | 'loyalty_up'
  | 'loyalty_down'
  | 'counter_custom'
  | 'counter_up'
  | 'counter_down'
  | 'commander_cast'
  | 'commander_uncast'
  | 'reveal'
  | 'unreveal'
  | 'show_to'
  | 'unshow_to'
  | 'attach'
  | 'detach'
  | 'clone'
  | 'take_control'
  | 'give_control'
  | 'give_control_pick'
  | 'play'
  | 'play_back_face'
  | 'play_face_down'
  | 'to_hand'
  | 'to_library_top'
  | 'to_library_bottom'
  | 'to_library_nth'
  | 'to_graveyard'
  | 'to_exile'
  | 'to_exile_face_down'
  | 'to_command'
  | 'to_sideboard'
  | 'let_look'
  | 'view'

/** A menu entry: what it says, and which run of the menu it belongs to. */
export interface PlayMenuAction {
  id: PlayMenuActionId
  label: string
  /** Entries are rendered in group order with a separator between groups. */
  group: 'state' | 'share' | 'look' | 'counters' | 'move' | 'view'
  /** A move that can't be undone by moving back (a token ceasing to exist). */
  destructive?: boolean
  /**
   * The seat a per-seat entry is about: a `show_to` / `unshow_to` entry's seat, or a
   * `let_look` entry's seat to hand the look to (`null` = nobody).
   */
  seat?: number | null
  /** The counter a `counter_up` / `counter_down` entry steps. */
  counter?: string
}

/**
 * A menu entry's stable render key — a per-counter entry shares its id with its siblings, and so
 * does a per-seat entry ("Show to Bob" and "Show to Cara" are both `show_to`; every `let_look`
 * target is `let_look`), so the id alone would repeat in a `v-for`.
 */
export function menuActionKey(action: Pick<PlayMenuAction, 'id' | 'seat' | 'counter'>): string {
  if (action.counter !== undefined) return `${action.id}:${action.counter}`
  if (action.seat !== undefined) return `${action.id}@${action.seat ?? 'nobody'}`
  return action.id
}

/**
 * Who is looking at the menu, for the entries that depend on it.
 *
 * `viewer` is the viewer's own seat — `null` for a spectator, who may act on nothing. `seats`
 * is everyone at the table (the give-control receivers come from it).
 */
export interface PlayMenuContext {
  viewer: Pick<PlaySeatSnapshot, 'id' | 'out'> | null
  seats: Pick<PlaySeatSnapshot, 'id' | 'name' | 'out'>[]
}

/**
 * A card face down in exile — foretold, hideaway, Gonti's loot. Its identity reaches only the
 * one seat in `visible_to` (the server's `view.rs` decides; `def: null` for everyone else).
 */
export function isFaceDownExile(card: PlayCardView): boolean {
  return card.zone === 'exile' && card.face_down
}

/**
 * Whether this seat may act on a card: the battlefield answers to its controller, a face-down
 * exiled card to its owner **and** its looker (`visible_to`), every other zone to its owner.
 * Mirrors the engine's `controlled`; the server checks again regardless.
 */
export function mayActOn(card: PlayCardView, seatId: number | null): boolean {
  if (seatId === null) return false
  if (card.zone === 'battlefield') return card.controller === seatId
  if (isFaceDownExile(card) && card.visible_to === seatId) return true
  return card.owner === seatId
}

/** "Only Ana may look" — who may look at a face-down exiled card, from its public `visible_to`. */
export function faceDownLookLabel(
  card: PlayCardView,
  seatId: number | null,
  seats: Pick<PlaySeatSnapshot, 'id' | 'name'>[],
): string {
  const looker = card.visible_to
  if (looker === null) return 'Nobody may look'
  if (looker === seatId) return 'Only you may look'
  const seat = seats.find((entry) => entry.id === looker)
  return seat ? `Only ${seat.name} may look` : 'Only another player may look'
}

/**
 * The zones whose cards everyone at the table may read (a face-down permanent aside) — and so
 * the zones a card's counters (and its commander casts) may be changed in. A face-down exiled
 * card is the exception: the engine refuses `counter` and `commander_cast` on one for every
 * seat, its looker included, so its menu offers neither ({@link faceDownExileActions}).
 */
const PUBLIC_ZONES: readonly PlayZone[] = ['battlefield', 'graveyard', 'exile', 'command']

/**
 * Is this one of {@link PUBLIC_ZONES} — a zone whose cards may take counters and commander
 * casts? Never a hand, a library (a revealed top included) or a sideboard: the engine's
 * `tracked_card` answers `wrong_zone` there. The zone viewer's steppers ask this too, so they
 * and the card menu can't drift apart.
 */
export function isPublicZone(zone: PlayZone): boolean {
  return PUBLIC_ZONES.includes(zone)
}

/**
 * May this viewer make a token copy of this card? Mirrors the engine's `clone_card` gate
 * (`view::sees_def` plus "not from a hand, a library or a sideboard" — a card shown on top of a
 * library is readable, but never copied): a seat still in the game
 * may copy any card it can read in a public zone — anyone's battlefield, graveyard, exile or
 * command zone.
 * "Can read" is exactly "the view gave it a `def`": the server strips the `def` off whatever the
 * viewer may not see (another seat's face-down permanent), so a card without one never offers
 * a copy. `zone` defaults to the card's own.
 */
export function canCopy(
  card: PlayCardView,
  viewer: Pick<PlaySeatSnapshot, 'out'> | null,
  zone: PlayZone = card.zone,
): boolean {
  if (!viewer || viewer.out) return false
  return card.def !== null && PUBLIC_ZONES.includes(zone)
}

/**
 * The seats the viewer may hand this card to (`give_control`): only a battlefield card the
 * viewer controls, and only to another seat still in the game — the engine refuses the viewer
 * itself and a seat that is `out`. Empty means the entry is not offered at all.
 */
export function controlReceivers<S extends Pick<PlaySeatSnapshot, 'id' | 'out'>>(
  card: PlayCardView,
  viewer: Pick<PlaySeatSnapshot, 'id' | 'out'> | null,
  seats: S[],
  zone: PlayZone = card.zone,
): S[] {
  if (!viewer || viewer.out || zone !== 'battlefield' || card.controller !== viewer.id) return []
  return seats.filter((seat) => seat.id !== viewer.id && !seat.out)
}

/**
 * Whether "play its back face" means anything for this card: a true double-faced card, whose
 * back has its own image (`back_image` — a modal DFC, a transforming card). A split, adventure
 * or flip card has several faces on **one** picture, and entering "as its back face" would
 * only change which half names it.
 */
export function canPlayBackFace(card: PlayCardView): boolean {
  const def = card.def
  return def !== null && def.faces.length > 1 && def.back_image
}

/**
 * What turning the card over (`toggle_face`) is called. On a double-faced card it really is a
 * transform; on a split / adventure / flip card (several faces, one image) it only changes
 * which half the card is called, so it says so.
 */
export function faceToggleLabel(card: PlayCardView): string {
  return card.def?.back_image ? 'Transform' : 'Switch half'
}

/** Whether this card's current face has a loyalty number worth stepping. */
function hasLoyalty(card: PlayCardView): boolean {
  const face = card.def?.faces[card.face_index] ?? card.def?.faces[0]
  return Boolean(face?.loyalty)
}

/**
 * Whether `card` may go into `seatId`'s sideboard: only a card that seat **owns** and that is
 * not a token (the engine's `not_sideboardable` otherwise — a borrowed permanent goes home to
 * its owner, and a token would stop existing rather than wait outside the game). Everything the
 * token dialog makes — emblems, dungeons, helper cards, a copy of any card — and every
 * `clone` copy is a `create_token`/`clone_card` token, so `is_token` covers them all. The menu's
 * "To sideboard" and the sideboard pile's drop both ask this one question.
 */
export function canSideboard(card: PlayCardView, seatId: number | null): boolean {
  return seatId !== null && card.owner === seatId && card.def !== null && !card.def.is_token
}

/**
 * The "enter showing the back face" twin of a Play/Cast entry, for a card that has a real
 * back. A face-up battlefield card is public, so naming the back face here leaks nothing.
 */
function pushBackFace(out: PlayMenuAction[], card: PlayCardView, verb: 'Play' | 'Cast') {
  if (!canPlayBackFace(card)) return
  const back = card.def?.faces[1]?.name
  out.push({
    id: 'play_back_face',
    label: back ? `${verb} as ${back}` : `${verb} back face`,
    group: 'state',
  })
}

/**
 * The menu of a face-down exiled card, for a seat that may act on it (its owner or its looker).
 *
 * Every move other than onto the battlefield lands in the **owner's** zone (the engine's rule),
 * so a looker who is not the owner reads "To owner's hand" — Gonti's controller can play the
 * card, but sending it "to hand" returns it to its owner. No "Transform": the engine refuses it
 * on a face-down exiled card, because its log line would say whether the card is double-faced.
 * Everything that needs to know what the card is — playing it as its back face, a token copy,
 * "View larger" — is offered only with its `def`, which the view gives the looker alone: an
 * owner who may not look still gets every move (it is their card) but nothing that would read
 * it. "To sideboard" is the owner's alone (the engine's `may_enter`), and never `give_control`
 * — that is a battlefield verb. Who may look goes to a seat still in the game, to myself, or to
 * nobody (`let_look`).
 */
function faceDownExileActions(
  card: PlayCardView,
  viewer: Pick<PlaySeatSnapshot, 'id' | 'out'>,
  seats: Pick<PlaySeatSnapshot, 'id' | 'name' | 'out'>[],
  commander: boolean,
): PlayMenuAction[] {
  const me = viewer.id
  const owner = card.owner === me
  const out: PlayMenuAction[] = [{ id: 'face_up', label: 'Turn face up', group: 'state' }]
  out.push({ id: 'play', label: 'Play', group: 'state' })
  pushBackFace(out, card, 'Play')
  out.push({ id: 'play_face_down', label: 'Play face down', group: 'state' })
  for (const seat of seats) {
    if (seat.id === card.visible_to || seat.id === me || seat.out) continue
    out.push({ id: 'let_look', label: `Let ${seat.name} look`, group: 'look', seat: seat.id })
  }
  if (card.visible_to !== me) {
    out.push({ id: 'let_look', label: 'Look at it myself', group: 'look', seat: me })
  }
  if (card.visible_to !== null) {
    out.push({ id: 'let_look', label: 'Let nobody look', group: 'look', seat: null })
  }
  if (canCopy(card, viewer, 'exile')) {
    out.push({ id: 'clone', label: 'Make a token copy', group: 'counters' })
  }
  const whose = (mine: string, theirs: string) => (owner ? mine : theirs)
  out.push(
    { id: 'to_hand', label: whose('To hand', "To owner's hand"), group: 'move' },
    {
      id: 'to_library_top',
      label: whose('To top of library', "To top of owner's library"),
      group: 'move',
    },
    {
      id: 'to_library_bottom',
      label: whose('To bottom of library', "To bottom of owner's library"),
      group: 'move',
    },
    {
      id: 'to_library_nth',
      label: whose('Into library, N-th from top…', "Into owner's library, N-th from top…"),
      group: 'move',
    },
    { id: 'to_graveyard', label: whose('To graveyard', "To owner's graveyard"), group: 'move' },
  )
  if (commander || (card.def?.is_companion ?? false)) {
    out.push({
      id: 'to_command',
      label: whose('To command zone', "To owner's command zone"),
      group: 'move',
    })
  }
  if (owner && !(card.def?.is_token ?? false)) {
    out.push({ id: 'to_sideboard', label: 'To sideboard', group: 'move' })
  }
  if (card.def) out.push({ id: 'view', label: 'View larger', group: 'view' })
  return out
}

/**
 * The entries a card's context menu may offer, given where it is and whose it is.
 *
 * Three rules shape the list, and they are the reason this is a function and not markup:
 *
 * 1. **Zone decides.** "Tap" is meaningless in a graveyard; "reveal" only means something in a
 *    hand; "play" means *to the battlefield* from anywhere else. A card in the command zone is
 *    "cast", because that is the word at the table.
 * 2. **Ownership decides.** Someone else's permanent offers taking control of it and a token
 *    copy of it ({@link canCopy}); a card in their graveyard, exile or command zone offers the
 *    copy. Everything else would be a button the engine answers `NotYourCard` to. Their hidden
 *    zones offer nothing at all. A spectator — and a seat that is out of the game, which the
 *    engine refuses everything but chat — gets only a closer look.
 * 3. **Format decides one thing.** Outside Commander the command zone exists but is never used,
 *    so it is not offered as a destination — an empty zone on the rail is fine, a "move to
 *    nowhere" menu entry is not. A **companion** is the exception: it lives there in every
 *    format, so it may always go back.
 *
 * The **sideboard** (cards that start outside the game) is a zone you only move cards in and
 * out of: a card there offers playing it (face up or down, or as its back face — the same
 * `move_card` with `face` a hand card gets) and every destination, and nothing else — the
 * engine refuses tapping, counters, revealing, flipping, copying or giving one. "To sideboard" is
 * offered only for a card I own that isn't a token ({@link canSideboard}).
 *
 * A **face-down card in exile** is the one card whose verbs depend on a seat other than its
 * owner or controller: it answers to its owner and to its `visible_to` seat ({@link mayActOn},
 * the engine's widened `controlled`) — see `faceDownExileActions`.
 *
 * A token is called out where it matters: moving one off the battlefield destroys it, so those
 * entries are marked destructive rather than silently eating the card.
 *
 * A card in my hand can also be **shown to one player** (every other seat in `ctx.seats`, an out
 * one included — it still watches): one "Show to <name>" per seat it isn't shown to yet, one
 * "Stop showing to <name>" per seat it is.
 *
 * `ctx` says who is looking; without it the viewer is taken to be a seated player still in the
 * game, and no give-control receiver or show target is known.
 */
export function menuActionsFor(
  card: PlayCardView,
  zone: PlayZone,
  isMine: boolean,
  format: string,
  ctx?: PlayMenuContext,
): PlayMenuAction[] {
  const out: PlayMenuAction[] = []
  const commander = format === 'commander'
  const token = card.def?.is_token ?? false
  const viewer = ctx ? ctx.viewer : { id: card.controller, out: false }
  const copy: PlayMenuAction = { id: 'clone', label: 'Make a token copy', group: 'counters' }

  // A face-down exiled card answers to its owner *and* its looker, and to nobody else — and a
  // closer look only for the one seat the view gave its `def` (a back has nothing to show).
  if (zone === 'exile' && card.face_down) {
    if (viewer && !viewer.out && mayActOn(card, viewer.id)) {
      return faceDownExileActions(card, viewer, ctx?.seats ?? [], commander)
    }
    return card.def ? [{ id: 'view', label: 'View larger', group: 'view' }] : []
  }

  if (!viewer || viewer.out) {
    // A spectator, or a seat out of the game: the engine takes no verb from either. A hand
    // card of someone else's reaches it only when revealed (or shown to it): a look, too.
    if (isMine || PUBLIC_ZONES.includes(zone) || (zone === 'hand' && card.def)) {
      out.push({ id: 'view', label: 'View larger', group: 'view' })
    }
    return out
  }

  if (!isMine) {
    // Someone else's card: the reaches across the table are taking control of a permanent
    // and copying anything public the view lets me read. Their hidden zones aren't even
    // visible, so there is nothing to look at.
    if (zone === 'battlefield') {
      out.push({ id: 'take_control', label: 'Take control', group: 'state' })
    }
    if (canCopy(card, viewer, zone)) out.push(copy)
    if (PUBLIC_ZONES.includes(zone)) {
      out.push({ id: 'view', label: 'View larger', group: 'view' })
    } else if (zone === 'hand' && card.def) {
      // A hand card of theirs only reaches this viewer when it was revealed or shown to them —
      // a look is all it offers (a long press on a phone has no hover preview to fall back on).
      out.push({ id: 'view', label: 'View larger', group: 'view' })
    }
    return out
  }

  if (zone === 'battlefield') {
    out.push(
      card.tapped
        ? { id: 'untap', label: 'Untap', group: 'state' }
        : { id: 'tap', label: 'Tap', group: 'state' },
    )
    out.push(
      card.face_down
        ? { id: 'face_up', label: 'Turn face up', group: 'state' }
        : { id: 'face_down', label: 'Turn face down', group: 'state' },
    )
  }
  if (zone === 'hand' || zone === 'sideboard') {
    out.push({ id: 'play', label: 'Play', group: 'state' })
    pushBackFace(out, card, 'Play')
    out.push({ id: 'play_face_down', label: 'Play face down', group: 'state' })
  }
  if (zone === 'hand') {
    out.push(
      card.revealed
        ? { id: 'unreveal', label: 'Stop revealing', group: 'state' }
        : { id: 'reveal', label: 'Reveal', group: 'state' },
    )
    for (const target of ctx ? shareTargets(ctx.seats, viewer.id) : []) {
      out.push(
        shownTo(card).includes(target.id)
          ? {
              id: 'unshow_to',
              label: `Stop showing to ${target.name}`,
              group: 'share',
              seat: target.id,
            }
          : { id: 'show_to', label: `Show to ${target.name}`, group: 'share', seat: target.id },
      )
    }
  }
  if (zone === 'graveyard' || zone === 'exile' || zone === 'command') {
    const verb = zone === 'command' ? 'Cast' : 'Play'
    out.push({ id: 'play', label: verb, group: 'state' })
    // A modal double-faced commander, or one coming back from a graveyard or exile.
    pushBackFace(out, card, verb)
  }
  if (zone === 'exile') {
    // A face-up exiled card of mine (the face-down one returned above).
    out.push({ id: 'face_down', label: 'Turn face down', group: 'state' })
  }
  if (zone !== 'sideboard' && (card.def?.faces.length ?? 0) > 1) {
    out.push({ id: 'transform', label: faceToggleLabel(card), group: 'state' })
  }

  if (zone === 'battlefield') {
    // A card carries at most `MAX_CARD_COUNTERS` names: at the cap only the ones it already
    // carries are offered (the engine refuses a new one).
    if (canAddCardCounter(card, '+1/+1')) {
      out.push({ id: 'plus_one', label: 'Add +1/+1', group: 'counters' })
    }
    if (canAddCardCounter(card, '-1/-1')) {
      out.push({ id: 'minus_one', label: 'Add −1/−1', group: 'counters' })
    }
    if (hasLoyalty(card)) {
      if (canAddCardCounter(card, 'loyalty')) {
        out.push({ id: 'loyalty_up', label: 'Loyalty +1', group: 'counters' })
      }
      // A counter floors at zero, so a step down from none changes nothing — and the engine
      // refuses an action that changes nothing rather than logging it.
      if ((card.counters.loyalty ?? 0) > 0) {
        out.push({ id: 'loyalty_down', label: 'Loyalty −1', group: 'counters' })
      }
    }
  }
  if (PUBLIC_ZONES.includes(zone)) {
    // Counters ride a card in every public zone (a suspended card's time counters in exile,
    // a graveyard card's), so each one already on it gets its own quick step.
    out.push(...counterSteps(card, zone))
    if (canAddCardCounter(card)) {
      out.push({ id: 'counter_custom', label: 'Add a counter…', group: 'counters' })
    }
    out.push(...commanderCastSteps(card))
  }
  if (zone === 'battlefield') {
    if (card.attached_to === null) {
      out.push({ id: 'attach', label: 'Attach to…', group: 'counters' })
    } else {
      out.push({ id: 'detach', label: 'Detach', group: 'counters' })
    }
    if (canCopy(card, viewer, zone)) out.push(copy)
    const receivers = ctx ? controlReceivers(card, viewer, ctx.seats, zone) : []
    const only = receivers.length === 1 ? receivers[0] : undefined
    if (only) {
      out.push({ id: 'give_control', label: `Give control to ${only.name}`, group: 'counters' })
    } else if (receivers.length > 1) {
      out.push({ id: 'give_control_pick', label: 'Give control to…', group: 'counters' })
    }
  } else if (canCopy(card, viewer, zone)) {
    // My graveyard, exile or command zone: a token copy of what is there.
    out.push(copy)
  }

  const moves: { id: PlayMenuActionId; label: string; from: PlayZone[] }[] = [
    {
      id: 'to_hand',
      label: 'To hand',
      from: ['battlefield', 'graveyard', 'exile', 'command', 'sideboard'],
    },
    {
      id: 'to_library_top',
      label: 'To top of library',
      from: ['battlefield', 'hand', 'graveyard', 'exile', 'command', 'sideboard'],
    },
    {
      id: 'to_library_bottom',
      label: 'To bottom of library',
      from: ['battlefield', 'hand', 'graveyard', 'exile', 'command', 'sideboard'],
    },
    {
      id: 'to_library_nth',
      label: 'Into library, N-th from top…',
      from: ['battlefield', 'hand', 'graveyard', 'exile', 'command', 'sideboard'],
    },
    {
      id: 'to_graveyard',
      label: 'To graveyard',
      from: ['battlefield', 'hand', 'exile', 'command', 'sideboard'],
    },
    {
      id: 'to_exile',
      label: 'To exile',
      from: ['battlefield', 'hand', 'graveyard', 'command', 'sideboard'],
    },
    {
      id: 'to_exile_face_down',
      label: 'Exile face down',
      from: ['battlefield', 'hand', 'graveyard'],
    },
    {
      id: 'to_command',
      label: 'To command zone',
      from: ['battlefield', 'hand', 'graveyard', 'exile', 'sideboard'],
    },
    {
      id: 'to_sideboard',
      label: 'To sideboard',
      from: ['battlefield', 'hand', 'graveyard', 'exile', 'command'],
    },
  ]
  const companion = card.def?.is_companion ?? false
  // `isMine` is control; the sideboard also needs ownership (a borrowed permanent goes home).
  const sideboardable = canSideboard(card, card.controller)
  for (const move of moves) {
    if (!move.from.includes(zone)) continue
    if (move.id === 'to_command' && !commander && !companion) continue
    if (move.id === 'to_sideboard' && !sideboardable) continue
    // A token that leaves the battlefield stops existing — say so before it happens.
    out.push({ id: move.id, label: move.label, group: 'move', destructive: token })
  }

  out.push({ id: 'view', label: 'View larger', group: 'view' })
  return out
}

/**
 * A "−1" for every counter on the card and a "+1" for each one no fixed entry already adds
 * (`+1/+1`, `-1/-1` and a planeswalker's `loyalty` have their own on the battlefield).
 */
function counterSteps(card: PlayCardView, zone: PlayZone): PlayMenuAction[] {
  const fixed = new Set<string>()
  if (zone === 'battlefield') {
    fixed.add('+1/+1')
    fixed.add('-1/-1')
    if (hasLoyalty(card)) fixed.add('loyalty')
  }
  const out: PlayMenuAction[] = []
  for (const chip of counterChips(card)) {
    if (chip.value <= 0) continue
    if (!fixed.has(chip.name)) {
      out.push({
        id: 'counter_up',
        label: `Add a ${chip.name} counter`,
        group: 'counters',
        counter: chip.name,
      })
    }
    // A planeswalker's loyalty already has its own "Loyalty −1".
    if (chip.name === 'loyalty' && fixed.has('loyalty')) continue
    out.push({
      id: 'counter_down',
      label: `Remove a ${chip.name} counter`,
      group: 'counters',
      counter: chip.name,
    })
  }
  return out
}

/**
 * Recording a commander's casts from the command zone (the tax is twice it). Only the owner's
 * own face-up commander — `menuActionsFor` is only asked about the viewer's own cards here, and
 * a commander someone else has taken control of is excluded, because the engine checks the
 * **owner**. "Undo" only while there is a cast to undo.
 */
function commanderCastSteps(card: PlayCardView): PlayMenuAction[] {
  if (!card.def?.is_commander || card.face_down || card.owner !== card.controller) return []
  const out: PlayMenuAction[] = [
    { id: 'commander_cast', label: 'Cast from command zone (+1 tax)', group: 'counters' },
  ]
  if ((card.commander_casts ?? 0) > 0) {
    out.push({ id: 'commander_uncast', label: 'Undo a cast (−1)', group: 'counters' })
  }
  return out
}

/** The menu's groups, in the order they render. */
export const PLAY_MENU_GROUPS = ['state', 'share', 'look', 'counters', 'move', 'view'] as const

/**
 * The counters a card carries, as chips, in a stable order. None on a face-down exiled card:
 * the engine clears them as it goes face down and refuses `counter` on one, so a badge there
 * could only be stale — and would single the card out.
 */
export function counterChips(card: PlayCardView): { name: string; value: number }[] {
  if (isFaceDownExile(card)) return []
  return Object.entries(card.counters)
    .filter(([, value]) => value !== 0)
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([name, value]) => ({ name, value }))
}

/** How many counters of every kind a card carries (for the accessible label). */
export function counterTotal(card: PlayCardView): number {
  return counterChips(card).reduce((sum, chip) => sum + Math.abs(chip.value), 0)
}

/** What a card is called when its identity is hidden from this viewer. */
export const PLAY_HIDDEN_CARD_NAME = 'Face-down card'

/** The name to show for a card — a hidden one has none to give. */
export function cardName(card: PlayCardView): string {
  if (!card.def) return PLAY_HIDDEN_CARD_NAME
  const face = card.def.faces[card.face_index] ?? card.def.faces[0]
  return face?.name ?? card.def.name
}

/**
 * A companion waiting in the command zone — the one command-zone card that is not a commander
 * (no commander damage, no tax), marked so nobody reads it as one. Once it leaves the zone it is
 * an ordinary card and wears no badge.
 */
export function isCompanionInCommand(card: PlayCardView): boolean {
  return card.zone === 'command' && (card.def?.is_companion ?? false)
}

/**
 * The commander casts to show on a card: none for a card this viewer can't read (`def: null`)
 * or one face down in exile — the server scrubs them there anyway; this keeps a stale or
 * unscrubbed count from ever marking a hidden card as a commander.
 */
export function commanderCastsShown(card: PlayCardView): number {
  if (!card.def || isFaceDownExile(card)) return 0
  return card.commander_casts ?? 0
}

/**
 * What a screen reader hears for one card: name first, then the state that matters at a
 * glance. Never colour or position alone — "the tapped one on the left" is not a label.
 */
export function cardAriaLabel(card: PlayCardView): string {
  const parts = [card.face_down && !card.def ? PLAY_HIDDEN_CARD_NAME : cardName(card)]
  if (isCompanionInCommand(card)) parts.push('companion')
  // A face-down exiled card shown to me is the one face-down card drawn face up, so the label
  // has to say why I can read it — and that nobody else can.
  if (isFaceDownExile(card) && card.def) parts.push('face down, only you can see it')
  else if (card.face_down) parts.push('face down')
  if (card.tapped) parts.push('tapped')
  const counters = counterChips(card)
  if (counters.length === 1 && counters[0]) {
    const chip = counters[0]
    parts.push(`${chip.value} ${chip.name} ${Math.abs(chip.value) === 1 ? 'counter' : 'counters'}`)
  } else if (counters.length > 1) {
    parts.push(counters.map((chip) => `${chip.value} ${chip.name}`).join(', '))
  }
  if (card.attached_to !== null) parts.push('attached')
  const casts = commanderCastsShown(card)
  if (casts > 0) {
    parts.push(`cast ${casts} ${casts === 1 ? 'time' : 'times'}, commander tax ${2 * casts}`)
  }
  return parts.join(', ')
}

/**
 * One line of the log, as it reads.
 *
 * The server writes the whole narration for an action ("Ana drew a card" — it knows the seat
 * name at the moment it happened, and it is the one place hidden information is phrased
 * safely), so an action line is shown as-is. A chat line arrives as bare speech and is
 * punctuated with the speaker here ("Ana: nice draw") — the two must be tellable apart at a
 * glance in a scrolling column, which is also why they are coloured and weighted
 * differently in `PlayLog`.
 */
export function logLine(entry: PlayLogEntry, seats: PlaySeatSnapshot[]): string {
  if (entry.seat === null || entry.kind === 'system') return entry.text
  const seat = seats.find((s) => s.id === entry.seat)
  if (!seat) return entry.text
  return entry.kind === 'chat' ? `${seat.name}: ${entry.text}` : entry.text
}

/** The dice a table can roll, plus the coin (which is its own action). */
export const PLAY_DICE = [4, 6, 8, 10, 12, 20] as const

/** The phases, in turn order, with the short label the bar shows. */
export const PLAY_PHASES = [
  { phase: 'untap', label: 'Untap' },
  { phase: 'upkeep', label: 'Upkeep' },
  { phase: 'draw', label: 'Draw' },
  { phase: 'main1', label: 'Main 1' },
  { phase: 'combat', label: 'Combat' },
  { phase: 'main2', label: 'Main 2' },
  { phase: 'end', label: 'End' },
] as const

/** Bounds the table's own prompts honour, so a prompt can't ask for something 422-able. */
/**
 * The most cards one library prompt may name — look at, mill, exile or reveal the top N.
 *
 * Mirrors the engine's `MAX_DRAW` (`api/src/play/types.rs`), the one bound every
 * library-count action (`draw`, `look_top`, `move_from_library`, `reveal_top`) is checked
 * against. One constant for all four prompts, so "mill 20" and "look at 20" can't disagree.
 */
export const PLAY_LIBRARY_COUNT_MAX = 30
/**
 * The deepest "N-th from the top" a prompt may ask for. Mirrors the engine's
 * `MAX_DECK_CARDS` (`api/src/play/types.rs`): past it `{ from_top }` is refused outright, and
 * below it a position deeper than the zone simply lands on the bottom.
 */
export const PLAY_LIBRARY_POSITION_MAX = 400
export const PLAY_TOKEN_COUNT_MAX = 20
/**
 * The engine's `MAX_COUNTER_NAME`. A longer name is not truncated server-side — the whole
 * `counter` action is refused — so the prompt clamps rather than letting a wordy counter
 * ("commander tax this turn") come back as an error the player can't connect to what they
 * typed.
 */
export const PLAY_COUNTER_NAME_MAX = 24

/**
 * The engine's life bounds (`MAX_LIFE_DELTA`, `MIN_LIFE`, `MAX_LIFE` in
 * `api/src/play/engine/mod.rs`): one `life` action moves the total by at most 1000, and the
 * total itself is clamped into −999..9999.
 */
export const PLAY_MAX_LIFE_DELTA = 1000
export const PLAY_MIN_LIFE = -999
export const PLAY_MAX_LIFE = 9999

/** What the life panel's "Set" box would send: the delta, or why it can't be sent. */
export type PlayLifeSet = { delta: number } | { error: string } | null

/**
 * Turn a typed life total into the one `life` delta that reaches it.
 *
 * The wire has no "set life", only a bounded step, so a jump the engine would refuse is caught
 * here with words the player can act on — the alternative is an `invalid` from the server and
 * a box still showing a number that never happened. `null` means "nothing to send" (an empty
 * box, or the total it already is).
 */
export function lifeSetDelta(raw: string, current: number): PlayLifeSet {
  const text = raw.trim()
  if (text === '') return null
  if (!/^[-−]?\d+$/.test(text)) return { error: 'Enter a whole number.' }
  const next = Number.parseInt(text.replace('−', '-'), 10)
  if (next < PLAY_MIN_LIFE || next > PLAY_MAX_LIFE) {
    return { error: `Life stays between ${PLAY_MIN_LIFE} and ${PLAY_MAX_LIFE}.` }
  }
  const delta = next - current
  if (delta === 0) return null
  if (Math.abs(delta) > PLAY_MAX_LIFE_DELTA) {
    return { error: `Change life by at most ${PLAY_MAX_LIFE_DELTA} at a time.` }
  }
  return { delta }
}

/**
 * Refusals that mean "the peek you are acting on is out of date": the server cleared it (a
 * shuffle, a draw, a mulligan, a card put into the library) or the card already left. Either
 * way nothing else in that peek can be trusted to be where it was shown.
 */
export const PLAY_PEEK_STALE_CODES: ReadonlySet<string> = new Set(['no_such_card', 'wrong_zone'])

/**
 * How long a touch/pen press has to sit still before it is a long press rather than a tap.
 *
 * Mirrors reka-ui's `ContextMenuRoot` `pressOpenDelay` default: past this the card's context
 * menu has opened under the finger, and the press that opened it must not *also* be read as a
 * tap when it lifts.
 */
export const PLAY_LONG_PRESS_MS = 700

/** Clamp an integer prompt answer into range, or null when it wasn't a number at all. */
export function parseCount(raw: string | null, min: number, max: number): number | null {
  if (raw === null) return null
  const value = Number.parseInt(raw.trim(), 10)
  if (!Number.isFinite(value)) return null
  return Math.min(max, Math.max(min, value))
}

// ---- server-drawn randomness ---------------------------------------------------------------
//
// The table never draws a result itself: every roll, flip and at-random pick is the server's,
// announced in one public `random` log line. What lives here is only what the client needs to
// *ask* — bounds mirrored from the engine so no control can request something it refuses, the
// descriptors the menus render, and the "which of these log lines are news" fold the
// announcement banner runs on.

/** The engine's `MAX_DICE`: dice in one `roll`. */
export const PLAY_DICE_MAX = 20
/** The engine's die bounds: `2..=1000` sides. */
export const PLAY_DIE_SIDES_MIN = 2
export const PLAY_DIE_SIDES_MAX = 1000

/** The custom-roll dialog's one-tap presets — the odd dice a card asks for, and 2d6/3d6. */
export const PLAY_DICE_PRESETS = [
  { count: 1, sides: 3 },
  { count: 1, sides: 7 },
  { count: 1, sides: 100 },
  { count: 2, sides: 6 },
  { count: 3, sides: 6 },
] as const

function clampInt(value: unknown, min: number, max: number, fallback: number): number {
  const n = typeof value === 'number' ? value : Number.parseInt(String(value ?? '').trim(), 10)
  if (!Number.isFinite(n)) return fallback
  return Math.min(max, Math.max(min, Math.round(n)))
}

/**
 * Clamp a custom roll into what the engine accepts: `1..=20` dice of `2..=1000` sides. Anything
 * that isn't a number at all falls back to one d6 — the die people mean when they don't say.
 */
export function clampRoll(count: unknown, sides: unknown): { count: number; sides: number } {
  return {
    count: clampInt(count, 1, PLAY_DICE_MAX, 1),
    sides: clampInt(sides, PLAY_DIE_SIDES_MIN, PLAY_DIE_SIDES_MAX, 6),
  }
}

/** "d6" for one die, "3d6" for several — the same notation the server's log line uses. */
export function diceLabel(count: number, sides: number): string {
  return count === 1 ? `d${sides}` : `${count}d${sides}`
}

/**
 * The `roll` action for a clamped request. `count` is omitted for a single die, so the
 * one-click d4…d20 entries send exactly what they always sent.
 */
export function rollAction(sides: number, count = 1): PlayAction {
  const clamped = clampRoll(count, sides)
  return clamped.count === 1
    ? { type: 'roll', sides: clamped.sides }
    : { type: 'roll', sides: clamped.sides, count: clamped.count }
}

/** The engine's `MAX_HAND_SIZE` (`api/src/play/types.rs`): the most a `mulligan` redraws. */
export const PLAY_HAND_SIZE_MAX = 30

/** The engine's `MAX_RANDOM_CARDS`: cards one `random_from_hand` may pick. */
export const PLAY_RANDOM_PICK_MAX = 20
/** The engine's `MAX_RANDOM_CANDIDATES`: ids one `random_card` may propose. */
export const PLAY_RANDOM_CANDIDATES_MAX = 100

/** The hand-wide at-random verbs, in menu order. */
export const PLAY_HAND_RANDOM = [
  { outcome: 'discard', label: 'Discard at random…', prompt: 'Discard how many cards at random?' },
  { outcome: 'exile', label: 'Exile at random…', prompt: 'Exile how many cards at random?' },
  { outcome: 'reveal', label: 'Reveal at random…', prompt: 'Reveal how many cards at random?' },
] as const satisfies readonly { outcome: PlayRandomHandOutcome; label: string; prompt: string }[]

/**
 * The hand menu's "at random" run (`PlayHandMenu`, beside reveal / show — the other verbs
 * done to a whole hand): nothing with an empty hand, and "Reveal at random" only while some
 * card is not revealed yet — the same no-op rule as "Reveal hand" (`handMenuItems`): the server
 * refuses a reveal, at random or not, over a hand that is all revealed already. The pick itself
 * is over the whole hand whatever is revealed or shown; this only decides what is offered.
 */
export function handRandomItems(
  hand: Pick<PlayCardView, 'revealed'>[],
): (typeof PLAY_HAND_RANDOM)[number][] {
  if (hand.length === 0) return []
  const allRevealed = hand.every((card) => card.revealed)
  return PLAY_HAND_RANDOM.filter((item) => item.outcome !== 'reveal' || !allRevealed)
}

/**
 * The most a hand-random prompt may ask for: the engine's cap, and never more than the hand
 * holds (it would clamp anyway, but a prompt offering 20 from a hand of 3 misleads). `0` means
 * there is nothing to pick from, and the entries are disabled.
 */
export function handRandomMax(handSize: number): number {
  return Math.max(0, Math.min(PLAY_RANDOM_PICK_MAX, Math.floor(handSize)))
}

/** The card types a "pick a … at random" may narrow to, in the order they are offered. */
export const PLAY_CARD_TYPES = [
  'Creature',
  'Instant',
  'Sorcery',
  'Land',
  'Artifact',
  'Enchantment',
  'Planeswalker',
  'Battle',
] as const
export type PlayCardType = (typeof PLAY_CARD_TYPES)[number]

/** One "a … card at random" entry: the type, and the ids it proposes as candidates. */
export interface PlayTypeBucket {
  type: PlayCardType
  ids: number[]
}

/**
 * Whether **everyone** at the table can read this card where it sits — the engine's
 * `view::sees_def` for nobody in particular, as far as one viewer's `CardView` can tell: it
 * has a definition and is face up. A face-down exiled card its looker (`visible_to`) receives
 * *with* its definition is still not public — this viewer may read it, the table may not —
 * so it is never a candidate for a pick at random, nor counted among them. Asked only of a
 * graveyard / exile card: a hand card shown to this viewer alone (`shown_to`) also arrives with
 * its definition, and is not public either.
 */
export function isPubliclyReadable(card: PlayCardView): boolean {
  return card.def !== null && !card.face_down
}

/**
 * Group a pile's cards by card type, for "pick a creature card at random".
 *
 * Read off the **front face** (a modal DFC in a graveyard is its front), only the part of the
 * type line before the dash (so a "— Elemental Creature" subtype can't count), and a card in
 * several types counts in each ("Artifact Creature" is both). A card the table can't see — no
 * definition, or face down, even a face-down exiled card this viewer may look at
 * (`isPubliclyReadable`) — is skipped: the engine only draws among cards everyone can read
 * and refuses a candidate list naming one that isn't. A bucket over the engine's candidate cap is left out
 * rather than truncated, because a truncated list would be a different, unfair pick.
 */
export function cardTypeBuckets(cards: PlayCardView[]): PlayTypeBucket[] {
  const byType = new Map<PlayCardType, number[]>()
  for (const card of cards) {
    if (!isPubliclyReadable(card) || !card.def) continue
    const typeLine = card.def.faces[0]?.type_line ?? ''
    const words = new Set((typeLine.split('—')[0] ?? '').split(/\s+/).filter(Boolean))
    for (const type of PLAY_CARD_TYPES) {
      if (!words.has(type)) continue
      const ids = byType.get(type) ?? []
      ids.push(card.id)
      byType.set(type, ids)
    }
  }
  return PLAY_CARD_TYPES.flatMap((type) => {
    const ids = byType.get(type)
    return ids && ids.length <= PLAY_RANDOM_CANDIDATES_MAX ? [{ type, ids }] : []
  })
}

/** The highest log id in a list (0 for none) — log ids are room-monotonic. */
export function maxLogId(entries: PlayLogEntry[]): number {
  return entries.reduce((max, entry) => Math.max(max, entry.id), 0)
}

/**
 * The `random` lines in `entries` that are news: newer than `watermark`, the highest id this
 * client has already accounted for. Returns them and the watermark to carry forward.
 *
 * The store moves the watermark to the end of every snapshot's log **without** announcing
 * anything — a snapshot is a backlog (the first hello, a reconnect, a resync), and replaying
 * its rolls would announce a die that landed minutes ago as though it just did. Only a patch,
 * which is something that happened *now*, runs through here.
 */
export function liveRandomEntries(
  watermark: number,
  entries: PlayLogEntry[],
): { fresh: PlayLogEntry[]; watermark: number } {
  const fresh = entries.filter((entry) => entry.kind === 'random' && entry.id > watermark)
  return { fresh, watermark: Math.max(watermark, maxLogId(entries)) }
}

/**
 * A "how many cards from the top" answer, as the 1-based position `{ from_top }` carries —
 * or null for anything that isn't one (a cancel, text, zero, past
 * {@link PLAY_LIBRARY_POSITION_MAX}).
 *
 * Strict where {@link parseCount} clamps: a count of "0" sensibly means "the least I may ask
 * for", but a position of "0" is a typo, and guessing "on top" for it would put a card
 * somewhere the player didn't say.
 */
export function parseFromTop(raw: string | null): number | null {
  if (raw === null) return null
  const match = /^\s*(\d+)\s*(?:st|nd|rd|th)?\s*$/i.exec(raw)
  if (!match?.[1]) return null
  const value = Number.parseInt(match[1], 10)
  if (value < 1 || value > PLAY_LIBRARY_POSITION_MAX) return null
  return value
}

/**
 * A "how many cards" answer for a **public, irreversible** library move (mill, exile from the
 * top, reveal) — an integer in 1..={@link PLAY_LIBRARY_COUNT_MAX}, or null for anything else
 * (a cancel, text, zero, a negative, past the bound).
 *
 * Strict where {@link parseCount} clamps: clamping is harmless for the private `look_top`
 * (the worst case is seeing one card more or fewer), but here a clamped "0" would mill a card
 * and a clamped "50" thirty, cards the player never asked to move, in front of the table.
 */
export function parseLibraryCount(raw: string | null): number | null {
  return parseStrictCount(raw, 1, PLAY_LIBRARY_COUNT_MAX)
}

/**
 * A whole number in `min..=max`, or null for anything else (a cancel, text, a fraction, a
 * sign, out of range) — never clamped. The rule behind {@link parseLibraryCount}, and behind
 * every other count that moves cards in front of the table (a random discard / exile, a
 * mulligan), where a clamped typo would move cards nobody asked to move.
 */
export function parseStrictCount(raw: string | null, min: number, max: number): number | null {
  if (raw === null) return null
  const match = /^\s*(\d+)\s*$/.exec(raw)
  if (!match?.[1]) return null
  const value = Number.parseInt(match[1], 10)
  if (value < min || value > max) return null
  return value
}

/** What a library pile says when its top is showing: "top card revealed: Ponder". */
export function revealedTopLabel(cards: PlayCardView[]): string {
  if (cards.length === 0) return ''
  const names = cards.map(cardName).join(', ')
  return cards.length === 1
    ? `top card revealed: ${names}`
    : `top ${cards.length} revealed: ${names}`
}
