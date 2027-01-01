// Version comparison for the packaged app's "please update" check: its own build version against
// `min_app_version` from GET /api/config. The web SPA is always the deployed version, so nothing
// on the site reads this.

/** One to three dot-separated numbers — what the API accepts for MIN_APP_VERSION — padded to
 * three (`1.2` is `1.2.0`); `null` for anything else. */
function parseVersion(version: string): [number, number, number] | null {
  const match = /^(\d{1,9})(?:\.(\d{1,9}))?(?:\.(\d{1,9}))?$/.exec(version.trim())
  if (!match) return null
  return [Number(match[1]), Number(match[2] ?? 0), Number(match[3] ?? 0)]
}

/**
 * Whether `current` is older than `minimum`. `false` when there is no minimum, and when either
 * version can't be read: a malformed value must never lock somebody out of a working app.
 */
export function isVersionBelow(current: string, minimum: string | null | undefined): boolean {
  if (!minimum) return false
  const have = parseVersion(current)
  const need = parseVersion(minimum)
  if (!have || !need) return false
  for (const i of [0, 1, 2] as const) {
    if (have[i] !== need[i]) return have[i] < need[i]
  }
  return false
}
