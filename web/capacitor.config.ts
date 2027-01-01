import type { CapacitorConfig } from '@capacitor/cli'

// The packaged mobile app's shell (docs/mobile-app.md): `npm run cap:sync` builds the SPA in
// Vite's `app` mode into `dist-app/` and copies it into `android/` and `ios/`.

const config: CapacitorConfig = {
  // PLACEHOLDER — needs a decision. The bundle id can't change once the app is in a store, and
  // the sign-in callback scheme derives from it. docs/mobile-app.md § Changing the bundle id
  // lists every other place that repeats it.
  appId: 'app.tcglense.mobile',
  appName: 'TCGLense',
  webDir: 'dist-app',
  // Not just tidier logs: the default prints every plugin result in a debug build, and secure
  // storage's results are the refresh token and the pending sign-in's verifier.
  loggingBehavior: 'none',
  // The oldest Chrome engine Vite's and Tailwind 4's output runs on. Below it the shell shows
  // `errorPath` (emitted by `appBuild()` in vite.config.ts) instead of a blank page.
  android: { minWebViewVersion: 111 },
  server: { errorPath: 'app-error.html' },
  plugins: {
    SystemBars: {
      // The page pads itself with `env(safe-area-inset-*)` (`--safe-*` in main.css), so the
      // plugin only has to report the insets, not inject its own CSS variables.
      insetsHandling: 'native',
      initialViewportFitValueHint: 'cover',
    },
  },
}

export default config
