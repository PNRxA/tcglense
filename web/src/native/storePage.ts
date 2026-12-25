/** PLACEHOLDER — the numeric id App Store Connect gives the app when its record is created. */
const APPLE_APP_ID: string | null = null

/** The app's page in the platform's store, or `null` while it has none. */
export function storePageUrl(platform: string, bundleId: string): string | null {
  if (platform === 'android') return `https://play.google.com/store/apps/details?id=${bundleId}`
  if (platform === 'ios' && APPLE_APP_ID) return `https://apps.apple.com/app/id${APPLE_APP_ID}`
  return null
}
