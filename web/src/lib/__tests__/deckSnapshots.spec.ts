import { describe, expect, it } from 'vitest'
import type { DeckSnapshotRestore, DeckSnapshotSummary } from '@/lib/api'
import {
  missingCardLine,
  restoreResultMessage,
  snapshotAbsoluteTime,
  snapshotCardCount,
  snapshotChangeSummary,
  snapshotOriginChip,
  snapshotRelativeTime,
  snapshotTitle,
} from '@/lib/deckSnapshots'

// The snapshots are the server's; these pin the strings the History panel prints for them.

function summary(over: Partial<DeckSnapshotSummary> = {}): DeckSnapshotSummary {
  return {
    id: 1,
    label: null,
    origin: 'manual',
    card_count: 60,
    created_at: '2026-12-01T10:00:00Z',
    ...over,
  }
}

const AT = Date.parse('2026-12-01T10:00:00Z')

describe('snapshotTitle', () => {
  it('is the label when there is one', () => {
    expect(snapshotTitle(summary({ label: 'Before the ramp swap' }))).toBe('Before the ramp swap')
  })

  it('falls back to when it was taken for a missing or blank label', () => {
    const when = snapshotAbsoluteTime('2026-12-01T10:00:00Z')
    expect(snapshotTitle(summary())).toBe(`Snapshot of ${when}`)
    expect(snapshotTitle(summary({ label: '   ' }))).toBe(`Snapshot of ${when}`)
  })
})

describe('snapshotOriginChip', () => {
  it('marks only the snapshots TCGLense took, saying which kind', () => {
    expect(snapshotOriginChip(summary())).toBeNull()
    const undo = snapshotOriginChip(summary({ origin: 'auto' }))
    expect(undo?.label).toBe('Automatic')
    expect(undo?.title).toContain('before a restore')
    const assistant = snapshotOriginChip(summary({ origin: 'assistant' }))
    expect(assistant?.label).toBe('Automatic')
    expect(assistant?.title).toContain("before an AI assistant's edit")
    // A restore undoes everything since — the owner's own later edits too, not just that one.
    expect(assistant?.title).toContain('undoing every change since')
  })
})

describe('snapshotRelativeTime', () => {
  it('counts up through minutes, hours and days', () => {
    const iso = '2026-12-01T10:00:00Z'
    expect(snapshotRelativeTime(iso, AT + 20_000)).toBe('just now')
    expect(snapshotRelativeTime(iso, AT + 60_000)).toBe('1 minute ago')
    expect(snapshotRelativeTime(iso, AT + 5 * 60_000)).toBe('5 minutes ago')
    expect(snapshotRelativeTime(iso, AT + 3 * 3_600_000)).toBe('3 hours ago')
    expect(snapshotRelativeTime(iso, AT + 2 * 86_400_000)).toBe('2 days ago')
  })

  it('reads a future time as just now and switches to the date past a week', () => {
    const iso = '2026-12-01T10:00:00Z'
    expect(snapshotRelativeTime(iso, AT - 60_000)).toBe('just now')
    expect(snapshotRelativeTime(iso, AT + 8 * 86_400_000)).toBe(snapshotAbsoluteTime(iso))
  })

  it('passes an unparseable time through', () => {
    expect(snapshotRelativeTime('nope', AT)).toBe('nope')
    expect(snapshotAbsoluteTime('nope')).toBe('nope')
  })
})

describe('snapshotCardCount', () => {
  it('pluralises', () => {
    expect(snapshotCardCount(summary({ card_count: 1 }))).toBe('1 card')
    expect(snapshotCardCount(summary({ card_count: 100 }))).toBe('100 cards')
  })
})

describe('missingCardLine', () => {
  it('counts regular + foil copies and names the section', () => {
    const line = missingCardLine({
      name: 'Old Card',
      section: 'Ramp',
      quantity: 1,
      foil_quantity: 1,
    })
    expect(line).toBe('2× Old Card (1 foil) — Ramp')
    expect(
      missingCardLine({ name: 'Old Card', section: 'Main', quantity: 3, foil_quantity: 0 }),
    ).toBe('3× Old Card — Main')
  })
})

describe('snapshotChangeSummary', () => {
  it('says "no changes" when the deck still matches', () => {
    expect(
      snapshotChangeSummary({ added: 0, removed: 0, changed: 0, finish_changed: 0, unchanged: 9 }),
    ).toBe('no changes')
    expect(
      snapshotChangeSummary({ added: 2, removed: 1, changed: 0, finish_changed: 0, unchanged: 9 }),
    ).toBe('2 added · 1 removed')
  })
})

describe('restoreResultMessage', () => {
  function result(over: Partial<DeckSnapshotRestore> = {}): DeckSnapshotRestore {
    return {
      deck: {} as DeckSnapshotRestore['deck'],
      restored: summary({ label: 'v1' }),
      undo_snapshot: summary({ id: 2, origin: 'auto', label: 'Before restoring “v1”' }),
      restored_cards: 60,
      skipped: [],
      ...over,
    }
  }

  it('names what came back and how to undo it', () => {
    const text = restoreResultMessage(result())
    expect(text).toContain('Restored “v1” — 60 cards.')
    expect(text).toContain('automatic snapshot, so you can undo this')
    expect(text).not.toContain('skipped')
  })

  it('counts the skipped cards', () => {
    const one = restoreResultMessage(
      result({ skipped: [{ name: 'Gone', section: 'Main', quantity: 1, foil_quantity: 0 }] }),
    )
    expect(one).toContain('1 card is no longer in the catalog and was skipped.')
    const two = restoreResultMessage(
      result({
        restored_cards: 1,
        skipped: [
          { name: 'Gone', section: 'Main', quantity: 1, foil_quantity: 0 },
          { name: 'Also gone', section: 'Main', quantity: 1, foil_quantity: 0 },
        ],
      }),
    )
    expect(two).toContain('— 1 card.')
    expect(two).toContain('2 cards are no longer in the catalog and were skipped.')
  })
})
