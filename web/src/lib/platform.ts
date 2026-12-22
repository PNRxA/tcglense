// The one question "is this the packaged mobile app?" (docs/mobile-app.md). App-only code sits
// behind `isNativeApp()` and lives in `src/native/`, reached through `src/native/load.ts`.

declare global {
  interface Window {
    /** Injected by the native shell before any page script runs. */
    Capacitor?: { isNativePlatform?: () => boolean }
  }
}

/**
 * True only in a build made for the app (`vite build --mode app`) that is running inside the
 * native shell. The mode is a build-time constant, so the website's bundle contains no path into
 * app mode at all, whatever a page or extension puts on `window`; the runtime half lets the same
 * app build be opened in an ordinary browser as a plain site.
 */
export function isNativeApp(): boolean {
  if (import.meta.env.MODE !== 'app') return false
  return window.Capacitor?.isNativePlatform?.() === true
}
