import {
  computed,
  inject,
  onScopeDispose,
  provide,
  ref,
  shallowRef,
  watch,
  type ComputedRef,
  type InjectionKey,
  type Ref,
} from 'vue'
import { usePlayRoomStore } from '@/stores/playRoom'
import { useWakeLock, type WakeLock } from '@/composables/useWakeLock'
import { usePlayLibrary, type PlayLibraryApi } from '@/composables/usePlayLibrary'
import {
  PLAY_COUNTER_NAME_MAX,
  PLAY_DEFAULT_DROP,
  PLAY_LONG_PRESS_MS,
  PLAY_HAND_RANDOM,
  boardHost,
  canSideboard,
  controlReceivers,
  exceedsDragThreshold,
  handRandomMax,
  isFaceDownExile,
  mayActOn as mayActOnCard,
  menuActionsFor,
  parseCount,
  pointToFraction,
  rollAction,
  type PlayMenuAction,
  type PlayMenuActionId,
  type PlayPoint,
} from '@/lib/playTable'
import {
  handMenuAction,
  shareTargets as shareTargetsOf,
  type PlayHandMenuItem,
  type PlayShareTarget,
} from '@/lib/playTableHand'
import type {
  PlayAction,
  PlayCardView,
  PlayDayNight,
  PlayDesignation,
  PlayPlacement,
  PlayRandomHandOutcome,
  PlaySeatFlag,
  PlayZone,
} from '@/lib/api/play'

/**
 * The table's engine: everything about *using* the table that isn't markup.
 *
 * The table is one shared machine — a drag that starts in the hand ends on the battlefield, a
 * keyboard shortcut acts on whatever the pointer is over, a peek opens the same viewer a
 * graveyard click does — so the state behind it is created once by `PlayTable` and handed down
 * through provide/inject rather than threaded as props through eight components. There is
 * exactly one instance per table.
 *
 * Five things here are worth reading before changing them:
 *
 * 1. **A press is not yet a gesture.** Every card is both a button (click = tap) and a draggable
 *    object, and the two can only be told apart by what the pointer does next. So a pointerdown
 *    records an origin and captures the pointer, a pointermove past
 *    {@link PLAY_DRAG_THRESHOLD} promotes it to a drag, and a pointerup decides: no promotion
 *    means the press was a click. Without the threshold every tap on a touchscreen would also
 *    write a position. A press that opened the card's context menu (a long press on touch) is
 *    spent: it is that gesture, and not also a tap.
 * 2. **Drop targets are discovered, not registered.** A drop is resolved by asking the document
 *    what is under the pointer (`elementFromPoint` → the nearest `[data-play-drop]`), which
 *    means a new drop target is one attribute on a div and nothing here changes. The drag ghost
 *    must therefore stay `pointer-events-none`, or every drop would land on the ghost.
 * 3. **Positions are streamed, then committed.** Dragging a permanent sends `set_position` at
 *    most every {@link POSITION_THROTTLE_MS} so the table stays live for everyone else without
 *    flooding the socket, and always sends a final one on drop — the throttled stream is a
 *    nicety, the commit is the truth.
 * 4. **Shortcuts belong to the table, not to whatever is on top of it.** A single letter acts
 *    on the card under the pointer, so the keyboard stands down entirely while a dialog, sheet
 *    or menu is open (see {@link overlayOpen}) and ignores auto-repeat — the two ways a
 *    shortcut turns into something nobody asked for.
 * 5. **Only a seat still in a live game acts.** Every verb that would change the game is
 *    gated on `canAct` — playing, I hold a seat, and that seat hasn't conceded — here as well
 *    as disabled in the UI, so a keyboard shortcut, a stale click and a drag already in flight
 *    all stop at the same line. `send` itself applies the same gates by action type, so a
 *    component that sends directly can't slip past them: the host's `set_active` / `end_game`
 *    ride `canHost` (an out host still runs the table), and `chat` rides `canChat` (any seat,
 *    out or not, before or after the end; never a spectator — the socket refuses a spectator
 *    everything). The log and looking through a pile keep working for everyone.
 */

/** How often a position update goes out while a card is still under the finger. */
const POSITION_THROTTLE_MS = 80

/** A press in progress, before or after it became a drag. */
export interface PlayDragState {
  cardId: number
  zone: PlayZone
  /** True once the pointer travelled past the drag threshold. */
  moved: boolean
  /** Where the press began, in viewport coordinates — the threshold measures from here. */
  originX: number
  originY: number
  /** Current pointer position, in viewport coordinates. */
  x: number
  y: number
  /** Where inside the card the pointer grabbed it, so the ghost doesn't jump. */
  grabX: number
  grabY: number
  /** The dragged card's on-screen size, so the ghost matches it. */
  width: number
  height: number
  /** `mouse` / `touch` / `pen` — only the latter two can become a long press. */
  pointerType: string
  /** When the press began (`Date.now()`), so its duration can be measured on the way up. */
  startedAt: number
}

/** What the zone viewer is currently showing. */
export type PlayViewerState =
  | { kind: 'zone'; seatId: number; zone: PlayZone }
  /** A private `look_top` / `search_library` answer — the cards live on `store.peek`. */
  | { kind: 'peek' }

/** A card pulled up large, either by hover/focus or pinned by "view larger". */
export interface PlayPreviewState {
  card: PlayCardView
  /** Where on screen the card sits, so the preview can be placed beside it. */
  anchor: { left: number; top: number; width: number; height: number }
  /** A pinned preview stays until dismissed; a hover preview follows the pointer away. */
  pinned: boolean
}

/** The table engine. The library verbs live in their own slice (`usePlayLibrary`). */
export interface PlayTableApi extends PlayLibraryApi {
  store: ReturnType<typeof usePlayRoomStore>
  /** The card the pointer or keyboard focus is on — what a bare `T`/`F` acts upon. */
  hoveredId: Ref<number | null>
  selectedId: Ref<number | null>
  drag: Ref<PlayDragState | null>
  preview: Ref<PlayPreviewState | null>
  viewer: Ref<PlayViewerState | null>
  tokenOpen: Ref<boolean>
  /** The custom-roll dialog ("3d6", "a d100"). */
  rollOpen: Ref<boolean>
  /**
   * Whether I may change the game: it is `playing`, I hold a seat, and that seat is not out.
   * False for a spectator, a seat that conceded and a finished game: every verb stands down.
   */
  canAct: ComputedRef<boolean>
  /** The host's two table verbs (`set_active`, `end_game`): host + playing, conceded or not. */
  canHost: ComputedRef<boolean>
  /** Whether I may chat: any seat, in the game or out of it. A spectator may not. */
  canChat: ComputedRef<boolean>
  /** Viewport narrower than Tailwind's `sm` — the phone layout. */
  isPhone: Ref<boolean>
  /** Viewport shorter than ~500px — a phone held sideways, where height is the scarce axis. */
  isShort: Ref<boolean>
  /**
   * Use the phone arrangement. True for a narrow viewport **or** a short one: a phone held
   * sideways is 844px wide, which is nobody's idea of narrow, and yet the desktop layout left
   * it a 2px-tall battlefield. Height is the axis the table is really short of.
   */
  compact: ComputedRef<boolean>
  /** The last pointer to touch the table was a finger or a pen, so hover means nothing. */
  coarsePointer: Ref<boolean>
  /** The phone's life sheet. */
  lifeOpen: Ref<boolean>
  /** The log's sheet, for every width that has no room for the log column. */
  logSheetOpen: Ref<boolean>
  /** Which opponent's board the phone has expanded, if any. */
  openOpponent: Ref<number | null>
  /** The battlefield card an "attach to…" is being picked for. */
  attachFor: Ref<number | null>
  /** The battlefield card a "give control to…" receiver is being picked for. */
  giveControlFor: Ref<number | null>
  logOpen: Ref<boolean>
  wakeLock: WakeLock
  /** Register my battlefield element — the coordinate space every drop resolves against. */
  setBattlefield: (el: HTMLElement | null) => void
  startCardDrag: (event: PointerEvent, card: PlayCardView, zone: PlayZone) => void
  hoverCard: (card: PlayCardView | null, el: HTMLElement | null, pointerType?: string) => void
  /** The hand card a tap has selected, if the action bar should be showing. */
  selectedHandCard: ComputedRef<PlayCardView | null>
  clearSelection: () => void
  pinPreview: (card: PlayCardView, el: HTMLElement | null) => void
  closePreview: () => void
  openViewer: (state: PlayViewerState) => void
  closeViewer: () => void
  /** Send one action if its gate allows; the action id (echoed on a refusal), or null. */
  send: (action: PlayAction) => number | null
  tapCard: (card: PlayCardView) => void
  playCard: (card: PlayCardView, at?: PlayPoint | null, faceDown?: boolean) => void
  moveCard: (card: PlayCardView, zone: PlayZone, opts?: MoveOptions) => void
  /** The action id of the move, so a peek can attribute a refusal to it; null if not sent. */
  moveLibraryCard: (cardId: number, zone: PlayZone, opts?: MoveOptions) => number | null
  /**
   * `entry` carries what a per-target entry names: `seat` is a `let_look` entry's target
   * (`null` = nobody) or a `show_to` / `unshow_to` entry's seat, `counter` the counter a
   * `counter_up` / `counter_down` entry steps; every other id ignores both.
   */
  runMenuAction: (id: PlayMenuActionId, card: PlayCardView, entry?: PlayMenuTarget) => void
  menuFor: (card: PlayCardView, zone: PlayZone) => ReturnType<typeof menuActionsFor>
  /** Every other seat at the table — whom my hand (or one card of it) can be shown to. */
  shareTargets: ComputedRef<PlayShareTarget[]>
  /** Send the one action a hand-level menu entry stands for (reveal/hide, show/stop showing). */
  runHandMenuItem: (item: PlayHandMenuItem) => void
  draw: (n: number) => void
  untapAll: () => void
  shuffle: () => void
  mulligan: () => void
  passTurn: () => void
  /** Roll `count` (default 1) dice of `sides` — the server draws and logs the result. */
  roll: (sides: number, count?: number) => void
  flipCoin: () => void
  /** Whether another seat is still in the game, so "random opponent" has someone to pick. */
  canPickOpponent: ComputedRef<boolean>
  /** Ask the server to pick a player (or an opponent) at random. Announces only. */
  randomPlayer: (opponent: boolean) => void
  /** How many cards a hand-random pick may ask for right now (0 = an empty hand). */
  handRandomLimit: ComputedRef<number>
  /** Discard / exile / reveal cards picked at random from my hand, after asking how many. */
  randomFromHand: (outcome: PlayRandomHandOutcome) => void
  /** Announce a card picked at random from a pile (optionally among `cards`). Moves nothing. */
  randomCard: (seatId: number, zone: 'graveyard' | 'exile', cards?: number[]) => void
  chat: (text: string) => void
  /** Step a named counter on a card (`counter`; result ≤ 0 removes it). */
  cardCounter: (card: PlayCardView, name: string, delta: number) => void
  /** Record (+1) or take back (−1) a cast of my commander from the command zone. */
  commanderCast: (card: PlayCardView, delta: number) => void
  /** Step one of my own player counters (free text, normalised by the engine). */
  playerCounter: (name: string, delta: number) => void
  commanderDamage: (fromSeat: number, delta: number) => void
  setDesignation: (designation: PlayDesignation, held: boolean) => void
  setSeatFlag: (flag: PlaySeatFlag, on: boolean) => void
  setDayNight: (value: PlayDayNight | null) => void
  /** Whether a card belongs to the viewer's own seat (so it may be acted on). */
  isMine: (card: PlayCardView) => boolean
  /**
   * Whether the viewer may act on a card at all — `isMine`, widened by exactly one case: a
   * face-down exiled card also answers to the seat that may look at it (`visible_to`).
   */
  mayActOn: (card: PlayCardView) => boolean
}

/** What a per-target menu entry names beside its id (see `PlayMenuAction`). */
export type PlayMenuTarget = Pick<PlayMenuAction, 'seat' | 'counter'>

export interface MoveOptions {
  placement?: PlayPlacement | null
  x?: number | null
  y?: number | null
  faceDown?: boolean | null
  /** Onto the battlefield face up: which face it enters showing (absent = the front). */
  face?: number | null
}

const PLAY_TABLE_KEY: InjectionKey<PlayTableApi> = Symbol('play-table')

/** Read the table engine `PlayTable` provided. Throws rather than silently doing nothing. */
export function usePlayTableContext(): PlayTableApi {
  const api = inject(PLAY_TABLE_KEY, null)
  if (!api) throw new Error('usePlayTableContext() outside of <PlayTable>')
  return api
}

/**
 * Keep `target` in step with a media query.
 *
 * `matchMedia` rather than a resize listener: the browser already knows the answer and tells us
 * when it changes, which is one subscription instead of a handler that runs on every pixel of a
 * drag-resize. Guarded on both sides because jsdom has no real media engine.
 */
function watchMedia(query: string, target: Ref<boolean>): void {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return
  let list: MediaQueryList
  try {
    list = window.matchMedia(query)
  } catch {
    return
  }
  target.value = list.matches
  const onChange = (event: MediaQueryListEvent) => {
    target.value = event.matches
  }
  list.addEventListener?.('change', onChange)
  onScopeDispose(() => list.removeEventListener?.('change', onChange))
}

/**
 * True for an element that Space/Enter already means something to — a button, a link, a menu
 * entry. Those two keys pass the turn, and a player whose focus is on "Draw" pressing Enter
 * means *draw*, not *draw and then hand the turn over*. The letter shortcuts have no such
 * clash, so they are not gated on this — a card is a button, and `T` on a focused card has to
 * keep working.
 */
function isActivatableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false
  return target.closest('a[href],button,summary,[role="menuitem"],[role="menuitemradio"]') !== null
}

/** True for a keystroke aimed at a text field — chat must never eat a shortcut key. */
function isTypingTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false
  if (target.isContentEditable) return true
  const tag = target.tagName
  return tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT'
}

/**
 * True while something modal owns the screen: a dialog (the zone viewer, the token and attach
 * dialogs, the concede confirm), the log sheet, or an open card/table menu.
 *
 * Single-letter shortcuts act on whatever the pointer last touched, which is exactly the wrong
 * thing to do while a player is reading their library or picking a token: moving the pointer
 * across an open dialog leaves `hoveredId` on a card behind it, so `S` would shuffle the very
 * library they are in the middle of searching. Keys that belong to an overlay (Escape, arrows,
 * Enter on a menu item) are the overlay's own, and reka handles them.
 *
 * The preview is the one exception, and carries `data-play-preview` to say so: it is a picture
 * that follows the pointer around the table rather than something that takes the screen, and
 * gating shortcuts on a hover would turn every shortcut off whenever a card is under the
 * pointer — which is to say, always.
 */
function overlayOpen(): boolean {
  if (typeof document === 'undefined') return false
  return (
    document.querySelector(
      '[role="dialog"]:not([data-play-preview]),[role="alertdialog"],[role="menu"]',
    ) !== null
  )
}

/** Create the table engine and provide it to the subtree. Called once, by `PlayTable`. */
export function usePlayTable(): PlayTableApi {
  const store = usePlayRoomStore()

  const hoveredId = ref<number | null>(null)
  const selectedId = ref<number | null>(null)
  const drag = shallowRef<PlayDragState | null>(null)
  const preview = shallowRef<PlayPreviewState | null>(null)
  const viewer = ref<PlayViewerState | null>(null)
  const tokenOpen = ref(false)
  const rollOpen = ref(false)
  const attachFor = ref<number | null>(null)
  const giveControlFor = ref<number | null>(null)
  const logOpen = ref(true)
  const lifeOpen = ref(false)
  const logSheetOpen = ref(false)
  const openOpponent = ref<number | null>(null)

  // The two shapes the table comes in. `sm` is Tailwind's own 640px boundary, so the classes in
  // the templates and the branches here agree about what "phone" means; `isShort` is the
  // landscape phone, where the scarce axis is height and the opponent strip has to go.
  const isPhone = ref(false)
  const isShort = ref(false)
  watchMedia('(max-width: 639.98px)', isPhone)
  watchMedia('(max-height: 500px)', isShort)
  const compact = computed(() => isPhone.value || isShort.value)

  /**
   * Whether the last pointer to touch the table was coarse (a finger, a pen).
   *
   * Seeded from `(pointer: coarse)` so the very first tap on a phone is already treated as
   * touch, then corrected by whatever actually arrives — a tablet with a mouse plugged in
   * should hover like a desktop, and a laptop with a touchscreen should not hover the moment
   * somebody prods it.
   */
  const coarsePointer = ref(false)
  watchMedia('(pointer: coarse)', coarsePointer)

  function notePointerType(type: string | undefined): void {
    if (type) coarsePointer.value = type !== 'mouse'
  }

  // A screen that dims mid-game is a real problem at a table where a turn can take minutes
  // without a touch; the lock is dropped the moment the game is over.
  const wakeLock = useWakeLock(() => store.status === 'playing')

  /**
   * The one gate on every verb. A room is only playable while it says `playing` — a lobby has
   * no table yet and a finished one is a result, which people keep looking at and talking
   * about long after the last action — and only by a seat still in it: the socket answers a
   * spectator `spectator` and a conceded seat `seat_out` for everything but chat, so offering
   * either of them a verb is offering a button that can only fail.
   */
  const canAct = computed(
    () => store.status === 'playing' && store.mySeat !== null && !store.mySeat.out,
  )
  /** The host keeps the table's two host verbs after conceding — someone has to end it. */
  const canHost = computed(() => store.status === 'playing' && store.isHost)
  const canChat = computed(() => store.mySeatId !== null)

  let battlefield: HTMLElement | null = null
  function setBattlefield(el: HTMLElement | null) {
    battlefield = el
  }

  /** Which gate an action rides — see note 5 above. */
  function allowed(action: PlayAction): boolean {
    switch (action.type) {
      case 'chat':
        return canChat.value
      case 'set_active':
      case 'end_game':
        return canHost.value
      default:
        return canAct.value
    }
  }

  function send(action: PlayAction): number | null {
    if (!allowed(action)) return null
    return store.send(action)
  }

  function isMine(card: PlayCardView): boolean {
    return store.mySeatId !== null && card.controller === store.mySeatId
  }

  function mayActOn(card: PlayCardView): boolean {
    // A seat out of the game is a spectator to the engine (note 5), so it acts on nothing — the
    // same collapse `menuActionsFor` makes. A finished game is `canAct`'s: the card is still
    // "mine to act on", its verbs just go flat, as on my own piles.
    const seat = store.mySeat
    return seat !== null && !seat.out && mayActOnCard(card, seat.id)
  }

  // ---- moves -------------------------------------------------------------------------

  function moveCard(card: PlayCardView, zone: PlayZone, opts: MoveOptions = {}) {
    if (!canAct.value) return
    send({
      type: 'move_card',
      card: card.id,
      zone,
      placement: opts.placement ?? null,
      x: opts.x ?? null,
      y: opts.y ?? null,
      face_down: opts.faceDown ?? null,
      // Only when asked: every other move keeps the exact frame it always sent.
      ...(opts.face != null ? { face: opts.face } : {}),
    })
  }

  /** The same move for a card the viewer only knows about through a peek. */
  function moveLibraryCard(cardId: number, zone: PlayZone, opts: MoveOptions = {}) {
    if (!canAct.value) return null
    return send({
      type: 'move_library_card',
      card: cardId,
      zone,
      placement: opts.placement ?? null,
      x: opts.x ?? null,
      y: opts.y ?? null,
      face_down: opts.faceDown ?? null,
    })
  }

  /**
   * Put a card onto my battlefield. Without a point (the menu's "Play", a double-click) no
   * position is sent at all: the server files the card into the row for its type beside what
   * is already there — a face-down card into the creature row, so its row can't give it away.
   */
  function playCard(card: PlayCardView, at: PlayPoint | null = null, faceDown = false) {
    moveCard(card, 'battlefield', {
      x: at?.x ?? null,
      y: at?.y ?? null,
      faceDown: faceDown ? true : null,
    })
  }

  function tapCard(card: PlayCardView) {
    if (!canAct.value || !isMine(card)) return
    send({ type: 'tap', card: card.id, tapped: !card.tapped })
  }

  // ---- pointer gestures --------------------------------------------------------------

  let lastPositionAt = 0
  /** The card a context menu opened on while its press was still in flight. */
  let menuCardId: number | null = null

  /** What is under this point that accepts a drop, if anything. */
  function dropTargetAt(x: number, y: number): { zone: PlayZone; seatId: number | null } | null {
    if (typeof document === 'undefined' || !document.elementFromPoint) return null
    // jsdom (and a document mid-teardown) can throw here; a drag that can't find a target
    // is a drop on nothing, which is already a case this handles.
    let el: Element | null = null
    try {
      el = document.elementFromPoint(x, y)
    } catch {
      return null
    }
    const target = el instanceof Element ? el.closest('[data-play-drop]') : null
    if (!(target instanceof HTMLElement)) return null
    const zone = target.dataset.playDrop as PlayZone | undefined
    if (!zone) return null
    const seat = target.dataset.playSeat
    return { zone, seatId: seat ? Number(seat) : null }
  }

  function battlefieldPoint(x: number, y: number): PlayPoint {
    if (!battlefield) return PLAY_DEFAULT_DROP
    return pointToFraction(battlefield.getBoundingClientRect(), x, y)
  }

  function onPointerMove(event: PointerEvent) {
    const state = drag.value
    if (!state) return
    const moved =
      state.moved ||
      exceedsDragThreshold(event.clientX - state.originX, event.clientY - state.originY)
    const next: PlayDragState = { ...state, x: event.clientX, y: event.clientY, moved }
    drag.value = next
    if (!next.moved) return
    // Hide any hover preview the moment a drag starts — a large image under the finger is
    // exactly what you don't want while placing a card.
    if (preview.value && !preview.value.pinned) preview.value = null
    if (state.zone !== 'battlefield') return
    const dragged = store.card(state.cardId)
    if (dragged && isPinnedUnderHost(dragged)) return
    const now = Date.now()
    if (now - lastPositionAt < POSITION_THROTTLE_MS) return
    lastPositionAt = now
    const point = battlefieldPoint(event.clientX, event.clientY)
    send({ type: 'set_position', card: state.cardId, x: point.x, y: point.y })
  }

  /**
   * Whether a battlefield card is drawn under a host on its own board.
   *
   * Such a card is drawn at its **host's** position (`battlefieldLayout`), whatever its own
   * `x`/`y` say — so a `set_position` for it is accepted, changes nothing anyone can see, and
   * the card snaps back under its host. Its position is the relationship; it moves with the
   * host, and the menu's "Detach" is how it gets a place of its own. A drag of one to another
   * zone (the graveyard, say) is still a move, and still works. Only a host on the same board
   * counts (`boardHost`, the layout's own rule): a card attached to another seat's permanent,
   * or whose host changed hands or left, is drawn at its own `x`/`y` and drags like any other.
   */
  function isPinnedUnderHost(card: PlayCardView): boolean {
    return boardHost(card, store.card) !== undefined
  }

  /**
   * Whether this press has already been spent opening the card's context menu.
   *
   * A long press on touch is *one* gesture that produces two events: the menu opens under the
   * finger (a `contextmenu` on Android, reka's own `pressOpenDelay` timer everywhere else) and
   * then the finger lifts, which the drag machine would otherwise read as a press that never
   * travelled — i.e. a tap. Tapping a permanent taps it, so a long press used to open the menu
   * *and* tap the card behind it, with the menu's own "Tap" entry then untapping it.
   */
  function pressWasLongPress(state: PlayDragState): boolean {
    if (menuCardId === state.cardId) return true
    const touchish = state.pointerType === 'touch' || state.pointerType === 'pen'
    return touchish && Date.now() - state.startedAt >= PLAY_LONG_PRESS_MS
  }

  function finishDrag(event: PointerEvent) {
    const state = drag.value
    drag.value = null
    detachPointer()
    if (!state) return
    const card = store.card(state.cardId)
    if (!card) return
    if (!state.moved) {
      // A press that never travelled: a click, unless it was long enough to be the gesture
      // that opened the menu — that one is already spent.
      if (pressWasLongPress(state)) return
      // On the battlefield a click is tap/untap; anywhere else it is just a selection (the
      // menu and double-click carry the verbs there).
      selectedId.value = card.id
      if (state.zone === 'battlefield' && isMine(card)) tapCard(card)
      return
    }
    const target = dropTargetAt(event.clientX, event.clientY)
    if (!target) {
      // Dropped on nothing. A battlefield card keeps wherever the stream last put it; a card
      // from elsewhere goes back where it was, which needs no action at all.
      if (state.zone === 'battlefield' && isMine(card) && !isPinnedUnderHost(card)) {
        const point = battlefieldPoint(event.clientX, event.clientY)
        send({ type: 'set_position', card: card.id, x: point.x, y: point.y })
      }
      return
    }
    if (target.zone === 'battlefield') {
      const point = battlefieldPoint(event.clientX, event.clientY)
      if (state.zone === 'battlefield' && isMine(card)) {
        // Drawn under its host (see `isPinnedUnderHost`), so there is nothing to send.
        if (!isPinnedUnderHost(card)) {
          send({ type: 'set_position', card: card.id, x: point.x, y: point.y })
        }
      } else if (isMine(card)) {
        moveCard(card, 'battlefield', { x: point.x, y: point.y })
      } else {
        // Someone else's permanent dragged onto my board: that's taking control of it.
        send({ type: 'take_control', card: card.id, x: point.x, y: point.y })
      }
      return
    }
    if (!isMine(card)) return
    if (target.zone === state.zone) return
    // The engine refuses a token or a borrowed card into the sideboard (`not_sideboardable`);
    // such a drop is a drop on nothing — the card stays where it was.
    if (target.zone === 'sideboard' && !canSideboard(card, store.mySeatId)) return
    moveCard(card, target.zone, { placement: 'top' })
  }

  function onPointerCancel() {
    drag.value = null
    detachPointer()
  }

  function onContextMenu() {
    const state = drag.value
    if (state) menuCardId = state.cardId
  }

  function attachPointer() {
    window.addEventListener('pointermove', onPointerMove)
    window.addEventListener('pointerup', finishDrag)
    window.addEventListener('pointercancel', onPointerCancel)
    // Capture: the trigger calls `preventDefault()` on its own handler, and a listener that
    // waited for the bubble phase would still see it — but capture keeps this independent of
    // whether anything downstream stops propagation.
    window.addEventListener('contextmenu', onContextMenu, true)
  }

  function detachPointer() {
    window.removeEventListener('pointermove', onPointerMove)
    window.removeEventListener('pointerup', finishDrag)
    window.removeEventListener('pointercancel', onPointerCancel)
    window.removeEventListener('contextmenu', onContextMenu, true)
  }

  function startCardDrag(event: PointerEvent, card: PlayCardView, zone: PlayZone) {
    // Left button / touch / pen only: the right button belongs to the context menu.
    if (event.button !== 0 || !canAct.value) return
    notePointerType(event.pointerType)
    const el = event.currentTarget
    const rect = el instanceof HTMLElement ? el.getBoundingClientRect() : null
    if (el instanceof HTMLElement && el.setPointerCapture) {
      // Capture keeps the gesture alive when the pointer leaves the card (which it does
      // immediately — that is the whole point of a drag).
      try {
        el.setPointerCapture(event.pointerId)
      } catch {
        // Some browsers refuse capture for a pointer that is already gone; the window
        // listeners below still see the rest of the gesture.
      }
    }
    hoveredId.value = card.id
    menuCardId = null
    drag.value = {
      cardId: card.id,
      zone,
      moved: false,
      pointerType: event.pointerType || 'mouse',
      startedAt: Date.now(),
      originX: event.clientX,
      originY: event.clientY,
      x: event.clientX,
      y: event.clientY,
      grabX: rect ? event.clientX - rect.left : 0,
      grabY: rect ? event.clientY - rect.top : 0,
      width: rect?.width ?? 90,
      height: rect?.height ?? 125,
    }
    attachPointer()
  }

  // ---- preview -----------------------------------------------------------------------

  function anchorOf(el: HTMLElement | null) {
    const rect = el?.getBoundingClientRect()
    return {
      left: rect?.left ?? 0,
      top: rect?.top ?? 0,
      width: rect?.width ?? 0,
      height: rect?.height ?? 0,
    }
  }

  /**
   * Point at a card.
   *
   * On a mouse this opens the hover preview, which is how you read a 90px card. On **touch it
   * deliberately does nothing but record what is under the finger**: `pointerenter` fires on the
   * way into a tap, so honouring it threw a full-screen card over the table every time someone
   * reached for their hand. A finger gets "View larger" from the long-press menu instead.
   *
   * `pointerType` comes straight off the event where there is one; a `focus` has none, and is
   * judged by whatever pointer was last seen (so a keyboard user still gets previews and a
   * phone user's tap-then-focus does not).
   */
  function hoverCard(card: PlayCardView | null, el: HTMLElement | null, pointerType?: string) {
    notePointerType(pointerType)
    hoveredId.value = card?.id ?? null
    if (preview.value?.pinned) return
    if (!card || drag.value || coarsePointer.value) {
      preview.value = null
      return
    }
    preview.value = { card, anchor: anchorOf(el), pinned: false }
  }

  function pinPreview(card: PlayCardView, el: HTMLElement | null) {
    preview.value = { card, anchor: anchorOf(el), pinned: true }
  }

  function closePreview() {
    preview.value = null
  }

  // A preview holds a copy of the card it was opened on, so it follows the store: a card that
  // lost its identity for this viewer (a `let_look` handed the look away) shows what the store
  // now says, and a card that left the table under it — including a face-down move that came
  // back re-minted under a new id, the old one in `removed`, or a hand card of theirs hidden
  // again or no longer shown to me — closes it instead of leaving a picture of a card nobody
  // can find. A peek's photograph is a library card that was never in the store, so its
  // absence there means nothing — but a revealed library top *is* the store's
  // (`library_top`), so a card the store held and then dropped closes it, whatever zone.
  watch(
    (): [number | undefined, PlayCardView | null] => {
      const id = preview.value?.card.id
      return [id, id === undefined ? null : (store.card(id) ?? null)]
    },
    ([id, fresh], [previousId, previous]) => {
      const current = preview.value
      if (!current) return
      if (fresh === null) {
        const dropped = previousId === id && previous !== null
        if (dropped || current.card.zone !== 'library') preview.value = null
        return
      }
      if (fresh && fresh !== current.card) preview.value = { ...current, card: fresh }
    },
  )

  // ---- zone viewer -------------------------------------------------------------------

  function openViewer(state: PlayViewerState) {
    viewer.value = state
  }

  function closeViewer() {
    viewer.value = null
    // A peek is a one-shot private answer; closing the viewer is what consumes it.
    if (store.peek) store.clearPeek()
  }

  // A peek arrives asynchronously (the server answers `look_top` / `search_library` privately),
  // so the viewer opens itself when one lands rather than the caller guessing at a delay.
  watch(
    () => store.peek,
    (peek) => {
      if (peek) viewer.value = { kind: 'peek' }
    },
  )

  // ---- table verbs -------------------------------------------------------------------

  const library = usePlayLibrary({ store, canAct, send, viewer })

  function draw(n: number) {
    if (!canAct.value) return
    send({ type: 'draw', n })
  }

  function untapAll() {
    if (!canAct.value) return
    send({ type: 'untap_all' })
  }

  function shuffle() {
    if (!canAct.value) return
    send({ type: 'shuffle' })
  }

  function mulligan() {
    if (!canAct.value) return
    const size = parseCount(window.prompt('Mulligan to how many cards?', '7'), 0, 20)
    if (size === null) return
    send({ type: 'mulligan', hand_size: size })
  }

  function passTurn() {
    if (!canAct.value || !store.isMyTurn) return
    send({ type: 'pass_turn' })
  }

  function roll(sides: number, count = 1) {
    if (!canAct.value) return
    send(rollAction(sides, count))
  }

  // ---- at random ---------------------------------------------------------------------
  //
  // The client never draws: each of these only asks, and the result is the server's `random`
  // log line, which every seat and spectator sees (and the banner announces).

  const canPickOpponent = computed(() =>
    store.seats.some((seat) => seat.id !== store.mySeatId && !seat.out),
  )

  function randomPlayer(opponent: boolean) {
    if (!canAct.value || store.mySeatId === null) return
    if (opponent && !canPickOpponent.value) return
    send({ type: 'random_player', opponent })
  }

  const handRandomLimit = computed(() => {
    const id = store.mySeatId
    return id === null ? 0 : handRandomMax(store.cardsIn(id, 'hand').length)
  })

  function randomFromHand(outcome: PlayRandomHandOutcome) {
    const max = handRandomLimit.value
    if (!canAct.value || max === 0) return
    const entry = PLAY_HAND_RANDOM.find((item) => item.outcome === outcome)
    const count = parseCount(window.prompt(entry?.prompt ?? 'How many cards?', '1'), 1, max)
    if (count === null) return
    send({ type: 'random_from_hand', count, outcome })
  }

  function randomCard(seatId: number, zone: 'graveyard' | 'exile', cards?: number[]) {
    if (!canAct.value || store.mySeatId === null) return
    send(
      cards && cards.length > 0
        ? { type: 'random_card', seat: seatId, zone, cards: [...cards] }
        : { type: 'random_card', seat: seatId, zone },
    )
  }

  function flipCoin() {
    if (!canAct.value) return
    send({ type: 'flip_coin' })
  }

  function chat(text: string) {
    if (!canChat.value) return
    const trimmed = text.trim()
    if (!trimmed) return
    send({ type: 'chat', text: trimmed.slice(0, 500) })
  }

  // ---- trackers: counters, designations, day/night --------------------------------
  //
  // Manual records only — nothing here draws a card for the monarch or ventures for the
  // initiative. Each is gated on `canAct` like every other verb — the game is on and my seat
  // is still in it (the engine refuses every move from a seat that is out, or a spectator);
  // the components also disable the buttons in the states the engine would refuse ("nothing
  // to change" for a no-op).

  function cardCounter(card: PlayCardView, name: string, delta: number) {
    if (!canAct.value) return
    addCounter(card, name, delta)
  }

  function commanderCast(card: PlayCardView, delta: number) {
    // The engine refuses a cast on a face-down exiled card for every seat (looker included).
    if (!canAct.value || isFaceDownExile(card)) return
    send({ type: 'commander_cast', card: card.id, delta })
  }

  function playerCounter(name: string, delta: number) {
    if (!canAct.value) return
    send({ type: 'player_counter', name, delta })
  }

  function commanderDamage(fromSeat: number, delta: number) {
    if (!canAct.value) return
    send({ type: 'commander_damage', from_seat: fromSeat, delta })
  }

  function setDesignation(designation: PlayDesignation, held: boolean) {
    if (!canAct.value) return
    send({ type: 'set_designation', designation, held })
  }

  function setSeatFlag(flag: PlaySeatFlag, on: boolean) {
    if (!canAct.value) return
    send({ type: 'set_seat_flag', flag, on })
  }

  function setDayNight(value: PlayDayNight | null) {
    if (!canAct.value) return
    send({ type: 'set_day_night', value })
  }

  // ---- the menu ----------------------------------------------------------------------

  const shareTargets = computed(() => shareTargetsOf(store.seats, store.mySeatId))

  function runHandMenuItem(item: PlayHandMenuItem) {
    if (!canAct.value) return
    send(handMenuAction(item))
  }

  function menuFor(card: PlayCardView, zone: PlayZone) {
    const actions = menuActionsFor(card, zone, isMine(card), store.format, {
      viewer: store.mySeat,
      seats: store.seats,
    })
    // `canAct` is the one gate (note 5): a finished game, a spectator and a conceded seat are
    // left only a closer look. `ctx` is passed for what the entries depend on (the copy,
    // give-control and face-down-exile `let_look` rules, and the seats a hand card can be
    // shown to); its own spectator/out collapse is the same predicate, so the two can't
    // disagree.
    return canAct.value ? actions : actions.filter((action) => action.id === 'view')
  }

  function addCounter(card: PlayCardView, name: string, delta: number) {
    // Refused by the engine for every seat on a face-down exiled card — never sent.
    if (isFaceDownExile(card)) return
    send({ type: 'counter', card: card.id, name, delta })
  }

  /**
   * Run one menu entry. `menuActionsFor` decides what may be offered; this does it.
   *
   * There is deliberately no `zone` argument: the card carries its own (`card.zone`), and a
   * second source of truth for "where is this" is exactly the kind of thing that drifts one
   * refactor later into a move from a zone the card already left.
   */
  function runMenuAction(id: PlayMenuActionId, card: PlayCardView, entry: PlayMenuTarget = {}) {
    const { counter } = entry
    const seat = entry.seat ?? null
    // "View larger" is not a game action, so it survives the end of the game.
    if (!canAct.value && id !== 'view') return
    switch (id) {
      case 'counter_up':
      case 'counter_down':
        if (counter) addCounter(card, counter, id === 'counter_up' ? 1 : -1)
        return
      case 'commander_cast':
      case 'commander_uncast':
        commanderCast(card, id === 'commander_cast' ? 1 : -1)
        return
      case 'tap':
      case 'untap':
        send({ type: 'tap', card: card.id, tapped: id === 'tap' })
        return
      case 'transform':
        send({ type: 'toggle_face', card: card.id })
        return
      case 'face_down':
      case 'face_up':
        send({ type: 'set_face_down', card: card.id, face_down: id === 'face_down' })
        return
      case 'plus_one':
        addCounter(card, '+1/+1', 1)
        return
      case 'minus_one':
        addCounter(card, '-1/-1', 1)
        return
      case 'loyalty_up':
        addCounter(card, 'loyalty', 1)
        return
      case 'loyalty_down':
        addCounter(card, 'loyalty', -1)
        return
      case 'counter_custom': {
        const answer = window.prompt('Counter name', 'charge')?.trim()
        if (!answer) return
        // Past `PLAY_COUNTER_NAME_MAX` the engine refuses the action rather than truncating
        // it, so clamp here; `trimEnd` because a cut mid-phrase leaves a trailing space, and
        // "poison " is a second counter as far as the map on the card is concerned.
        const name = answer.slice(0, PLAY_COUNTER_NAME_MAX).trimEnd()
        if (!name) return
        addCounter(card, name, 1)
        return
      }
      case 'reveal':
      case 'unreveal':
        send({ type: 'reveal', card: card.id, revealed: id === 'reveal' })
        return
      case 'show_to':
      case 'unshow_to':
        // Only this card, to only that seat — and only while it stays in my hand.
        if (seat === null) return
        send({ type: 'show_hand', seat, cards: [card.id], shown: id === 'show_to' })
        return
      case 'attach':
        attachFor.value = card.id
        return
      case 'detach':
        send({ type: 'attach', card: card.id, to: null })
        return
      case 'clone':
        send({ type: 'clone_card', card: card.id })
        return
      case 'give_control': {
        // Offered only with exactly one seat to give it to; re-read here so a seat that went
        // out since the menu opened is never the one it lands on.
        const receivers = controlReceivers(card, store.mySeat, store.seats)
        const to = receivers.length === 1 ? receivers[0] : undefined
        if (to) send({ type: 'give_control', card: card.id, to: to.id })
        return
      }
      case 'give_control_pick':
        giveControlFor.value = card.id
        return
      case 'take_control':
        // No position: the card's spot on *their* board is the same grid slot as one on mine,
        // so it would land dead on my own card — the server slots it into my row instead.
        send({ type: 'take_control', card: card.id, x: null, y: null })
        return
      case 'play':
        playCard(card)
        return
      case 'play_face_down':
        playCard(card, null, true)
        return
      case 'play_back_face':
        // No position, like "Play": the server files it into the row its back face's type is.
        moveCard(card, 'battlefield', { face: 1 })
        return
      case 'to_hand':
        moveCard(card, 'hand')
        return
      case 'to_library_top':
        moveCard(card, 'library', { placement: 'top' })
        return
      case 'to_library_bottom':
        moveCard(card, 'library', { placement: 'bottom' })
        return
      case 'to_library_nth': {
        const placement = library.askFromTop()
        if (placement) moveCard(card, 'library', { placement })
        return
      }
      case 'to_graveyard':
        moveCard(card, 'graveyard', { placement: 'top' })
        return
      case 'to_exile':
        moveCard(card, 'exile', { placement: 'top' })
        return
      case 'to_exile_face_down':
        // Lands in the owner's exile, face down, with only me allowed to look (the server sets
        // `visible_to`). From an unrevealed hand it comes back under a new id.
        moveCard(card, 'exile', { placement: 'top', faceDown: true })
        return
      case 'let_look':
        send({ type: 'let_look', card: card.id, seat })
        return
      case 'to_command':
        moveCard(card, 'command')
        return
      case 'to_sideboard':
        moveCard(card, 'sideboard')
        return
      case 'view':
        pinPreview(card, null)
        return
    }
  }

  /**
   * The hand card a tap has selected — what the phone's action bar acts on.
   *
   * Scoped to the hand because that is the row with no room for a context menu affordance and
   * no double-tap on a first visit: a tap selects, and the bar names the three things you
   * actually do with a card in hand. A selection that has since left the hand (it was played,
   * or drawn away) simply stops being one.
   */
  const selectedHandCard = computed(() => {
    const id = selectedId.value
    if (id === null) return null
    const card = store.card(id)
    return card && card.zone === 'hand' && isMine(card) ? card : null
  })

  function clearSelection() {
    selectedId.value = null
  }

  // ---- keyboard ----------------------------------------------------------------------

  /** The card a bare shortcut acts on: what the pointer is over, else what was last clicked. */
  const focusCard = computed(() => {
    const id = hoveredId.value ?? selectedId.value
    return id === null ? null : (store.card(id) ?? null)
  })

  function onKeyDown(event: KeyboardEvent) {
    if (event.defaultPrevented || event.metaKey || event.ctrlKey || event.altKey) return
    // A held key repeats ~30×/s. Every verb here is a socket frame, so an `S` leant on for a
    // second is thirty shuffles, `too_fast`, and a 4008 close — and none of them is a verb
    // anyone means more than once.
    if (event.repeat) return
    // Chat is a text field on the same screen as every single-letter shortcut, so typing
    // must never be interpreted as a table command.
    if (isTypingTarget(event.target)) return
    // Escape dismisses the preview whatever else is up, and whether or not the game is still
    // on — a pinned card is readable long after the last action, and must stay closable.
    if (event.key === 'Escape') {
      if (preview.value) {
        event.preventDefault()
        closePreview()
      }
      return
    }
    if (overlayOpen()) return
    // Every shortcut below is a game verb: a spectator, a conceded seat and a finished game
    // have none (the verbs check again; this keeps `preventDefault` off keys that do nothing).
    if (!canAct.value) return
    const card = focusCard.value
    switch (event.key.toLowerCase()) {
      case 't':
        if (card && isMine(card) && card.zone === 'battlefield') {
          event.preventDefault()
          tapCard(card)
        }
        return
      case 'f':
        if (card && isMine(card) && card.zone === 'battlefield') {
          event.preventDefault()
          send({ type: 'set_face_down', card: card.id, face_down: !card.face_down })
        }
        return
      case 'd':
        event.preventDefault()
        draw(1)
        return
      case 'u':
        event.preventDefault()
        untapAll()
        return
      case 's':
        event.preventDefault()
        shuffle()
        return
      case ' ':
      case 'enter':
        if (!store.isMyTurn || isActivatableTarget(event.target)) return
        event.preventDefault()
        passTurn()
        return
    }
  }

  function onWindowPointerDown(event: PointerEvent) {
    notePointerType(event.pointerType)
  }

  /**
   * Hold the page still underneath the table.
   *
   * The room view mounts the table `fixed inset-0`, but the app shell it is drawn over is still
   * in the flow — and on a phone the site footer stacks to ~1200px, so the "page" behind the
   * table is scrollable and a stray vertical swipe drags the footer up over the game. Locking
   * the document while the table is mounted is what any fullscreen surface does (the dialog
   * primitives here do the same); it is restored exactly as it was on the way out, so a table
   * that unmounts never leaves the rest of the app unable to scroll.
   */
  if (typeof document !== 'undefined') {
    const root = document.documentElement
    const body = document.body
    const previous = { root: root.style.overflow, body: body?.style.overflow ?? '' }
    root.style.overflow = 'hidden'
    if (body) body.style.overflow = 'hidden'
    onScopeDispose(() => {
      root.style.overflow = previous.root
      if (body) body.style.overflow = previous.body
    })
  }

  if (typeof window !== 'undefined') {
    window.addEventListener('keydown', onKeyDown)
    // A `focus` carries no pointer type, and on touch a tap focuses the card it hit — so the
    // preview has to know what kind of pointer the page is being driven by even when the
    // event that asks for it doesn't say.
    window.addEventListener('pointerdown', onWindowPointerDown, true)
    onScopeDispose(() => {
      window.removeEventListener('keydown', onKeyDown)
      window.removeEventListener('pointerdown', onWindowPointerDown, true)
    })
  }
  onScopeDispose(detachPointer)

  const api: PlayTableApi = {
    store,
    hoveredId,
    selectedId,
    drag,
    preview,
    viewer,
    tokenOpen,
    rollOpen,
    canAct,
    canHost,
    canChat,
    isPhone,
    isShort,
    compact,
    coarsePointer,
    lifeOpen,
    logSheetOpen,
    openOpponent,
    attachFor,
    giveControlFor,
    logOpen,
    wakeLock,
    setBattlefield,
    startCardDrag,
    hoverCard,
    selectedHandCard,
    clearSelection,
    pinPreview,
    closePreview,
    openViewer,
    closeViewer,
    send,
    tapCard,
    playCard,
    moveCard,
    moveLibraryCard,
    runMenuAction,
    menuFor,
    shareTargets,
    runHandMenuItem,
    draw,
    untapAll,
    shuffle,
    mulligan,
    ...library,
    passTurn,
    roll,
    flipCoin,
    canPickOpponent,
    randomPlayer,
    handRandomLimit,
    randomFromHand,
    randomCard,
    chat,
    cardCounter,
    commanderCast,
    playerCounter,
    commanderDamage,
    setDesignation,
    setSeatFlag,
    setDayNight,
    isMine,
    mayActOn,
  }
  provide(PLAY_TABLE_KEY, api)
  return api
}
