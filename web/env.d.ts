/// <reference types="vite/client" />

interface ImportMetaEnv {
  readonly VITE_API_URL?: string
  // The packaged app only: the site's address, when it isn't VITE_API_URL's origin.
  readonly VITE_PUBLIC_SITE_URL?: string
  // Injected at build time from package.json via a `define` in vite.config.ts.
  readonly VITE_APP_VERSION: string
}

interface ImportMeta {
  readonly env: ImportMetaEnv
}
