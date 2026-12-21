// Where a scanning session writes: the collection (the default), the wish list, one binder
// (optionally "only fill its reserved gaps"), or one deck. The scan page carries the choice as
// a compact string key — the `?to=` deep link other pages use to send the user straight into a
// session for that target, and the value remembered in the scan preferences:
//
//   collection · wishlist · binder:<id> · binder:<id>:gaps · deck:<id>
//
// Anything else (a typo, a non-numeric id, an old shape) parses as the collection — a scan
// that lands somewhere unexpected is worse than one that lands in the default place. Whether
// the binder or deck still exists is the page's question (its lists), not this parser's.

export type ScanDestinationKey =
  | { kind: 'collection' }
  | { kind: 'wishlist' }
  | { kind: 'binder'; binderId: number; gapsOnly: boolean }
  | { kind: 'deck'; deckId: number }

export const COLLECTION_DESTINATION: ScanDestinationKey = { kind: 'collection' }

function parseId(raw: string | undefined): number | null {
  if (!raw || !/^[1-9]\d{0,15}$/.test(raw)) return null
  const id = Number(raw)
  return Number.isSafeInteger(id) ? id : null
}

/** Read a destination key (a `?to=` value or a stored preference). Never throws: an unknown
 * or malformed key is the collection. A repeated query param (an array) takes its first. */
export function parseScanDestination(raw: unknown): ScanDestinationKey {
  const value = Array.isArray(raw) ? raw[0] : raw
  if (typeof value !== 'string') return COLLECTION_DESTINATION
  const parts = value.trim().split(':')
  const [kind, id, flag] = parts
  if (parts.length === 1 && kind === 'wishlist') return { kind: 'wishlist' }
  if (kind === 'binder' && (parts.length === 2 || (parts.length === 3 && flag === 'gaps'))) {
    const binderId = parseId(id)
    if (binderId != null) return { kind: 'binder', binderId, gapsOnly: parts.length === 3 }
  }
  if (kind === 'deck' && parts.length === 2) {
    const deckId = parseId(id)
    if (deckId != null) return { kind: 'deck', deckId }
  }
  return COLLECTION_DESTINATION
}

/** The key's string form — the inverse of {@link parseScanDestination}. */
export function formatScanDestination(key: ScanDestinationKey): string {
  switch (key.kind) {
    case 'collection':
    case 'wishlist':
      return key.kind
    case 'binder':
      return `binder:${key.binderId}${key.gapsOnly ? ':gaps' : ''}`
    case 'deck':
      return `deck:${key.deckId}`
  }
}

/** Whether two keys name the same place — the same surface, binder or deck. A binder's
 * gaps-only flag is a way of writing to it, not a different place, so it is ignored. */
export function sameScanTarget(a: ScanDestinationKey, b: ScanDestinationKey): boolean {
  if (a.kind !== b.kind) return false
  if (a.kind === 'binder' && b.kind === 'binder') return a.binderId === b.binderId
  if (a.kind === 'deck' && b.kind === 'deck') return a.deckId === b.deckId
  return true
}

/** The scan page's route for a destination — what a "Scan cards into …" link elsewhere in the
 * app points at, so no page hand-types the `?to=` key. Every destination, the collection
 * included, carries its explicit `?to=`: a link that names a place must land there, while only
 * the bare `/scan` (the nav entry) resumes the last destination remembered in the preferences. */
export function scanRoute(key: ScanDestinationKey): { path: '/scan'; query: { to: string } } {
  return { path: '/scan', query: { to: formatScanDestination(key) } }
}
