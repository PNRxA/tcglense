import { ApiError, type Card, type CollectionQuantities } from '@/lib/api'
import type { ScanDestinationKey } from '@/lib/scanDestination'

// The scan session's destination seam: one small strategy per kind of place a scanned card can
// be written to. The session (`useScanSession`) owns the rapid-add rhythm — tentative match,
// commit on the next scan/Stop/leave, the log, Undo — and asks the active writer to do the one
// write; the writer hands back a **receipt** that is everything its own Undo needs, so a logged
// entry can be undone after the user has moved on to another destination.

/** Regular + foil counts (absolute for a holding, copies to add for a binder or deck). */
export type ScanCounts = CollectionQuantities

/** How a destination's counts read. `absolute`: the panel edits the holding's total (owned +
 * the scanned copy), the twin surfaces' PUT. `additive`: the panel edits the copies to put in
 * now, starting from zero (a binder placement, a deck add). */
export type ScanCountMode = 'absolute' | 'additive'

/** What one committed write changed, in the terms its Undo needs. */
export type ScanReceipt =
  | {
      kind: 'holdings'
      surface: 'collection' | 'wishlist'
      game: string
      cardId: string
      previous: ScanCounts
      next: ScanCounts
    }
  | {
      kind: 'binder'
      game: string
      binderId: number
      cardId: string
      /** Every slot the placement filled, with the finish it put there. */
      placed: Array<{ position: number; foil: boolean }>
      /** Copies the server added to the collection to cover the placement, per finish. */
      addedToCollection: ScanCounts
      /** Slots that were a reserved gap before the write (and the card each waited for). */
      gaps: Array<{ position: number; cardId: string }>
    }
  | {
      kind: 'deck'
      game: string
      deckId: number
      sectionId: number
      sectionName: string
      cardId: string
      added: ScanCounts
    }

/** Why a commit didn't land — the session keeps the card tentative in every case. */
export type ScanCommitCode =
  /** A linked binder the collection can't cover: ask before adding to the collection. */
  | 'not_in_collection'
  /** "Only fill reserved gaps" and no gap waits for this card. */
  | 'no_reserved_gap'
  /** A deck's automatic filing has no safe section for this card: pick one. */
  | 'needs_section'
  /** The server refused the write for a reason it named (a full binder, a gone deck, …) — the
   * message is that reason; retrying the same write won't help, discarding or another
   * destination will. */
  | 'refused'
  /** A transport failure or a server error — worth retrying once the connection is back. */
  | 'failed'

/** Part of a write that landed although the commit as a whole failed (a two-finish binder
 * placement whose rollback couldn't take everything back) — logged so Undo can reach it. */
export interface ScanLanded {
  receipt: ScanReceipt
  /** The copies that landed, per finish (the log row's counts). */
  counts: ScanCounts
}

export class ScanCommitError extends Error {
  readonly code: ScanCommitCode
  readonly landed?: ScanLanded

  constructor(code: ScanCommitCode, message: string, landed?: ScanLanded) {
    super(message)
    this.name = 'ScanCommitError'
    this.code = code
    this.landed = landed
  }
}

/** HTTP statuses that are worth a plain retry (timeout, rate limit) even though they are 4xx. */
const TRANSIENT_CLIENT_STATUSES = new Set([401, 408, 429])

/** The client's own wording for an error response with no reason in its body. */
const GENERIC_MESSAGE = /^Request failed with status \d+$/

/** A writer's generic failure: a non-transient 4xx that carries the server's reason is
 * `refused` with that reason; anything else (offline, a 5xx, a timeout) is `failed` with the
 * writer's own `fallback` wording. */
export function scanWriteError(error: unknown, fallback: string): ScanCommitError {
  if (
    error instanceof ApiError &&
    error.status >= 400 &&
    error.status < 500 &&
    !TRANSIENT_CLIENT_STATUSES.has(error.status) &&
    error.message.trim().length > 0 &&
    !GENERIC_MESSAGE.test(error.message)
  ) {
    return new ScanCommitError('refused', error.message)
  }
  return new ScanCommitError('failed', fallback)
}

/** Per-commit options the session passes through. */
export interface ScanCommitOptions {
  /** The user's explicit yes to adding uncovered copies to the collection (a linked binder's
   * per-card consent, or the session switch). Never set by the SPA on its own. */
  addToCollection: boolean
}

/** The outcome of undoing one entry: `ok` when everything was reversed; otherwise `done`
 * says whether anything was (so the entry leaves the log) and `problems` what couldn't be. */
export interface ScanUndoResult {
  done: boolean
  problems: string[]
}

/** The writer for one destination. */
export interface ScanWriter {
  mode: ScanCountMode
  /** Write `counts` of `card` (absolute totals, or copies to add) — `previous` is the
   * absolute baseline an `absolute` writer replaces. Rejects with a {@link ScanCommitError}. */
  commit(
    card: Card,
    counts: ScanCounts,
    previous: ScanCounts,
    opts: ScanCommitOptions,
  ): Promise<ScanReceipt>
}

/** A destination as the page shows it. */
export interface ScanDestinationInfo {
  key: ScanDestinationKey
  /** Short name for chips and the log: "Collection", "Wish list", the binder's or deck's name. */
  name: string
  /** In a sentence: "your collection", "your wish list", "Trade binder", "Atraxa deck". */
  phrase: string
}
