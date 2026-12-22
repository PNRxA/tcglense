// Presentation rules every paired-device kind shares (printers, life counters, card displays) —
// pure, so they're unit-tested apart from the components: the chip shape, "how long ago", the
// presence line and the model line.

export interface StatusChip {
  label: string
  /** Chip classes over the status tokens (`bg-<token>/15 text-<token>`), never palette classes. */
  classes: string
}

export const MUTED_CHIP = 'bg-muted text-muted-foreground'

/** A compact "how long ago" for a timestamp (`just now`, `5 min ago`, `3 h ago`, a date). */
export function timeAgo(iso: string | null, now: number = Date.now()): string | null {
  if (!iso) return null
  const then = new Date(iso).getTime()
  if (Number.isNaN(then)) return null
  const seconds = Math.max(0, Math.round((now - then) / 1000))
  if (seconds < 60) return 'just now'
  const minutes = Math.round(seconds / 60)
  if (minutes < 60) return `${minutes} min ago`
  const hours = Math.round(minutes / 60)
  if (hours < 24) return `${hours} h ago`
  return new Date(then).toLocaleDateString(undefined, {
    year: 'numeric',
    month: 'short',
    day: 'numeric',
  })
}

/** An always-on device's connection line: online, when it was last seen, or never. (A card
 *  display sleeps between check-ins, so it never uses this — see `lib/cardDisplays.ts`.) */
export function devicePresence(
  device: { online: boolean; last_seen_at: string | null },
  now?: number,
): StatusChip & { detail: string | null } {
  if (device.online) return { label: 'Online', classes: 'bg-success/15 text-success', detail: null }
  const ago = timeAgo(device.last_seen_at, now)
  return {
    label: 'Offline',
    classes: MUTED_CHIP,
    detail: ago ? `Last seen ${ago}` : 'Not connected yet',
  }
}

/** "ATOM Printer · firmware 0.1.0" — whatever the device reported, or null. */
export function deviceModelLine(device: {
  model: string | null
  firmware: string | null
}): string | null {
  const parts = [
    device.model ?? null,
    device.firmware ? `firmware ${device.firmware}` : null,
  ].filter((part): part is string => Boolean(part))
  return parts.length ? parts.join(' · ') : null
}
