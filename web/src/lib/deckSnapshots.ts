import type {
  DeckDiffSummary,
  DeckSnapshotMissingCard,
  DeckSnapshotRestore,
  DeckSnapshotSummary,
} from '@/lib/api'
import { summaryLabel } from '@/lib/deckDiff'

// Wording for the deck History panel (issue #764). The snapshots, their diffs and restores are
// the server's; this module only turns them into the short strings the panel prints, kept out
// of the component so the exact wording can be pinned.

/** The label cap — the server's `MAX_SNAPSHOT_LABEL` (the section-name grain). */
export const SNAPSHOT_LABEL_MAX = 100

/** The manual-snapshot budget per deck — the server's `MAX_MANUAL_SNAPSHOTS`. The server is
 * the one that refuses a 26th (a `422` the panel shows verbatim); this only words the hint. */
export const SNAPSHOT_MANUAL_MAX = 25

const absoluteFormat = new Intl.DateTimeFormat(undefined, {
  dateStyle: 'medium',
  timeStyle: 'short',
})

/** `10 Dec 2026, 14:05` (locale-shaped), or the raw string when it isn't a date. */
export function snapshotAbsoluteTime(iso: string): string {
  const at = Date.parse(iso)
  return Number.isNaN(at) ? iso : absoluteFormat.format(at)
}

/** A snapshot's name: its label, or — the owner gave none — when it was taken. */
export function snapshotTitle(snapshot: DeckSnapshotSummary): string {
  const label = snapshot.label?.trim()
  return label ? label : `Snapshot of ${snapshotAbsoluteTime(snapshot.created_at)}`
}

/** The marker of a snapshot TCGLense took itself — before a restore (`auto`, the restore's undo)
 * or before an AI assistant's deck edit (`assistant`, at most one per half hour per deck;
 * restoring one undoes every change since, the owner's own included) — or `null` for one the
 * owner took. Both kinds read as "Automatic"; the title says which. */
export function snapshotOriginChip(
  snapshot: DeckSnapshotSummary,
): { label: string; title: string } | null {
  switch (snapshot.origin) {
    case 'auto':
      return { label: 'Automatic', title: 'Taken by TCGLense just before a restore' }
    case 'assistant':
      return {
        label: 'Automatic',
        title:
          "Taken by TCGLense just before an AI assistant's edit — restoring it puts the deck " +
          'back as it was then, undoing every change since',
      }
    default:
      return null
  }
}

/** `just now` / `5 minutes ago` / `3 hours ago` / `2 days ago`, then the absolute date past a
 * week. `now` is a parameter so the wording is pure (and testable); a clock skew that puts the
 * snapshot in the future reads as `just now`. */
export function snapshotRelativeTime(iso: string, now: number): string {
  const at = Date.parse(iso)
  if (Number.isNaN(at)) return iso
  const seconds = Math.max(0, Math.round((now - at) / 1000))
  if (seconds < 60) return 'just now'
  const minutes = Math.floor(seconds / 60)
  if (minutes < 60) return `${minutes} minute${minutes === 1 ? '' : 's'} ago`
  const hours = Math.floor(minutes / 60)
  if (hours < 24) return `${hours} hour${hours === 1 ? '' : 's'} ago`
  const days = Math.floor(hours / 24)
  if (days < 7) return `${days} day${days === 1 ? '' : 's'} ago`
  return snapshotAbsoluteTime(iso)
}

/** `60 cards` / `1 card` — the snapshot's deck-proper copies. */
export function snapshotCardCount(snapshot: DeckSnapshotSummary): string {
  const n = snapshot.card_count
  return `${n.toLocaleString()} card${n === 1 ? '' : 's'}`
}

/** One missing (or skipped) card: `2× Sol Ring (1 foil) — Ramp`. The copies are regular +
 * foil, the deck page's grain. */
export function missingCardLine(card: DeckSnapshotMissingCard): string {
  const copies = card.quantity + card.foil_quantity
  const foil = card.foil_quantity > 0 ? ` (${card.foil_quantity} foil)` : ''
  return `${copies}× ${card.name}${foil} — ${card.section}`
}

/** The sentence after a restore: what came back, and how to undo it. */
export function restoreResultMessage(result: DeckSnapshotRestore): string {
  const n = result.restored_cards
  const copies = `${n.toLocaleString()} card${n === 1 ? '' : 's'}`
  const skipped = result.skipped.length
  const skippedClause = skipped
    ? ` ${skipped} card${skipped === 1 ? ' is' : 's are'} no longer in the catalog and ${
        skipped === 1 ? 'was' : 'were'
      } skipped.`
    : ''
  return (
    `Restored “${snapshotTitle(result.restored)}” — ${copies}.${skippedClause} ` +
    'The deck as it was just before is saved as an automatic snapshot, so you can undo this.'
  )
}

/** The diff's one-line summary, worded for a snapshot: `3 added · 1 removed`, or `no changes`
 * when the deck still matches it. */
export function snapshotChangeSummary(summary: DeckDiffSummary): string {
  const unchanged = summary.added + summary.removed + summary.changed + summary.finish_changed === 0
  return unchanged ? 'no changes' : summaryLabel(summary)
}
