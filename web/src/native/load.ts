// The website's only doors into `src/native/`, each a dynamic import behind a build-time
// condition: a website build drops the imports, so it ships none of this directory and none of
// the native plugins. Call them behind `isNativeApp()`; import nothing else here from outside.

function websiteBuild(): Promise<never> {
  return Promise.reject(new Error('app-only code in a website build'))
}

export const loadBoot = () =>
  import.meta.env.PROD && import.meta.env.MODE !== 'app' ? websiteBuild() : import('./boot')

export const loadSession = () =>
  import.meta.env.PROD && import.meta.env.MODE !== 'app' ? websiteBuild() : import('./session')

export const loadSaveFile = () =>
  import.meta.env.PROD && import.meta.env.MODE !== 'app' ? websiteBuild() : import('./saveFile')
