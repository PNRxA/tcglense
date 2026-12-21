// The live game's background refresh: with a paired life-counter device (or another tab, an
// assistant) able to change a game, the open game re-reads itself every few seconds — but only
// when it can matter and can't hurt. Pure, so it's unit-tested apart from the query.

/** How often the open live game re-reads itself while it may be changed elsewhere. */
export const LIVE_REFRESH_MS = 5_000

export interface LiveRefreshState {
  /** The server serves life-counter devices (`life_devices_enabled`). */
  devicesEnabled: boolean
  /** The game is still being played (a finished one never changes on a device). */
  active: boolean
  /** Taps are waiting to be sent… */
  pending: boolean
  /** …or any live-game write is in flight (a tap commit, a correction, an undo, a finish —
   *  `useLifeSession`'s one write guard): a read now could land after the write's authoritative
   *  response and briefly resurrect the old state, so the refresh waits until all settle. */
  committing: boolean
}

/** The query's `refetchInterval`: {@link LIVE_REFRESH_MS} or off. (A hidden tab never
 *  refetches — `refetchIntervalInBackground: false`.) */
export function liveRefreshInterval(state: LiveRefreshState): number | false {
  if (!state.devicesEnabled || !state.active || state.pending || state.committing) return false
  return LIVE_REFRESH_MS
}
