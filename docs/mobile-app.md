# The mobile app

The iOS and Android app is the `web/` SPA in a [Capacitor](https://capacitorjs.com) shell: the
same code and the same pages, packaged with the app and loaded from the device. It lives in this
repository (`web/android/`, `web/ios/`, `web/src/native/`). The rules a change must keep are in
[`invariants.md`](./invariants.md#the-packaged-mobile-app); why sign-in and CORS work this way is
in [`tradeoffs.md`](./tradeoffs.md#app-sign-in).

**Status:** the app's web half has been run against a real API in headless Chromium, and GitHub
Actions builds the Android debug APK. That APK has never been installed or run, on a phone or an
emulator, and the iOS project has never been opened in Xcode. See
[What is tested](#what-is-and-isnt-tested).

## How it works

The webview loads the built SPA from `https://localhost` (Android) or `capacitor://localhost`
(iOS). Every API call, card image and the play socket goes to `VITE_API_URL`, so all of them are
cross-origin.

- **App or website** is one question, `isNativeApp()` in `web/src/lib/platform.ts`. It needs both a
  build made with `vite build --mode app` and the native shell around the page. The mode is a
  build-time constant, so the website's bundle contains none of the app's code or plugins (its
  entry chunk grew by about 90 bytes).
- **App-only code** is `web/src/native/`. The rest of the SPA reaches it only through `load.ts`:

| File | What it does |
|------|--------------|
| `boot.ts`, `routes.ts` | Before the first navigation: the site's address, the app's `/login`, and the pages that open on the site instead |
| `AppRoot.vue`, `useAppShell.ts` | The root component around `App.vue`; connects links, back button, sign-in callback, status bar and the retry after an offline start |
| `session.ts`, `secureValue.ts` | The refresh token: Keychain / Keystore storage, and what each answer to a refresh means |
| `signIn.ts`, `AppSignInView.vue` | Sign-in through the system browser |
| `UpdateRequired.vue`, `useUpdateRequired.ts`, `storePage.ts` | The blocking screen for `MIN_APP_VERSION` |
| `links.ts`, `browser.ts` | Which links leave the app |
| `backButton.ts` | Android's back button: closes what covers the page, then goes back |
| `app-error.html` | The plain page the shell shows when it can't show the app |
| `saveFile.ts` | Exports go to the share sheet, because a webview has no downloads |

**Requests** all use `credentials: 'omit'` (decided in `lib/api/client.ts`). The server never allows
the app's origin credentials, so the browser would discard any other answer.

**Signing in** opens the site's `/cli-login` in the system browser and waits for
`<bundle id>:/auth/callback`. The pending sign-in (its `state` and PKCE verifier) is kept in secure
storage for a day, so it survives the OS killing the app, and a sign-up that waits for an email. A
callback is ignored unless a sign-in is pending and its `state` matches. "Open the browser again"
reopens the same page rather than starting over, because the link emailed to somebody signing up
carries that `state`.

**Refreshing** goes through the auth store's own queue, one at a time. The new token is stored
before anything uses the answer. A `401` is read by its `code`, never by its message:

| Answer | What the app does |
|--------|-------------------|
| `200` | Store the new token, then use the session. If it can't be stored, revoke it and sign out |
| Offline, timeout, `5xx`, any other `4xx`, a `401` with no `code` or an unknown one | Keep the token; try again later |
| `401 refresh_superseded` | Use a newer stored token if there is one. Otherwise the answer that carried it was lost: sign out |
| `401 refresh_invalid` | Clear storage, sign out |
| `401 refresh_missing` | Keep the token and say the server isn't accepting app sign-ins |

**Pages that open on the site:** `/docs`, `/cli-login`, `/oauth/authorize`, and the password-reset
and emailed-link pages. `/register` leads to the app's sign-in screen, whose "Create an account"
opens the site's own form.

### Versions and plugins

Capacitor **8**, not 9: version 9's CLI needs Node 24, and this project still supports Node 22.

| Package | Why |
|---------|-----|
| `@capacitor/app` | The callback URL, the app's version and id, the back button |
| `@capacitor/browser` | SFSafariViewController / Custom Tab |
| `@aparajita/capacitor-secure-storage` | Keychain / Keystore. MIT, one maintainer, a release for each Capacitor major (8.0.1 in September 2026) |
| `@capacitor/filesystem`, `@capacitor/share` | Exports |
| `SystemBars` (in `@capacitor/core`) | Status bar color; it replaces `@capacitor/status-bar` |

**Logging is off** (`loggingBehavior: 'none'` in `web/capacitor.config.ts`), in debug builds too.
Capacitor's default prints every plugin result to logcat and the Xcode console, which includes the
refresh token each time it is read. The page's own `console` output is off with it on Android; to
see it, inspect the page from desktop Chrome (`chrome://inspect`).

**Android's web view** must be version 111 or newer, the oldest that Vite's and Tailwind 4's output
runs on (`android.minWebViewVersion`). An older one gets `app-error.html`, which says what to
update.

## Server settings

The app can't work with a server until its operator sets the first two:

| Variable | Value |
|----------|-------|
| `APP_AUTH_REDIRECT_URIS` | `app.tcglense.mobile:/auth/callback` (the bundle id, then `:/auth/callback`) |
| `CORS_ALLOWED_ORIGINS` | `capacitor://localhost,https://localhost` |
| `PUBLIC_SITE_URL` | The site's address, where the browser half of sign-in happens |
| `MIN_APP_VERSION` | Optional: the oldest app version the server supports |

## Building

| Build variable | Meaning |
|----------------|---------|
| `VITE_API_URL` | **Required.** The site's bare origin, e.g. `https://tcglense.com`. The build stops without it |
| `VITE_PUBLIC_SITE_URL` | Only when the site's address isn't the API's. Also a bare origin |

Both must be `https`: Android blocks plain `http` from the app. The build accepts `http` for
`localhost`, `127.0.0.1` and `[::1]` only, to try the app build in a desktop browser; an APK built
that way can't reach its server.

```sh
cd web
npm ci
VITE_API_URL=https://tcglense.com npm run cap:sync   # build dist-app/, copy it into both projects
```

`npm run build:app` only builds; `npm run cap:sync-only` only copies. Run `cap:sync` again after
every change to the web code or to a plugin.

**Android** needs JDK 21 and the Android SDK (platform 36, build-tools 35.0.0), with `ANDROID_HOME`
set or `sdk.dir` in `web/android/local.properties`:

```sh
cd web/android && ./gradlew assembleDebug   # app/build/outputs/apk/debug/app-debug.apk
```

The `Mobile app` workflow (`.github/workflows/mobile.yml`) does the same on pull requests that
touch the web app, and keeps the APK as an artifact for a week. It builds against
`https://tcglense.com` unless the repository variable `MOBILE_API_URL` says otherwise.

**iOS** needs a Mac with Xcode. Dependencies come through Swift Package Manager, so there is no
CocoaPods step. The app targets iOS 16.4, the oldest Safari engine Tailwind 4 supports.

```sh
cd web && npx cap open ios   # then pick a team under Signing & Capabilities, and Run
```

**The version** is `web/package.json`'s, so `MIN_APP_VERSION` compares like with like. Gradle reads
it at build time; `cap:sync` writes it into the Xcode project, which is committed, so run it after a
release bump. A pre-release such as `0.38.0-rc.1` has limits:

- Android gives it the same `versionCode` as `0.38.0`, so the Play Console accepts only one of them.
  It reports the full version, which `MIN_APP_VERSION` can't compare, so it is never told to update.
- iOS drops the suffix, because Apple accepts numbers only. It reports `0.38.0`.

## Changing the bundle id

`app.tcglense.mobile` is a **placeholder**. The id can't change once the app is in a store. Decide
it first, then change every one of these:

1. `web/capacitor.config.ts`: `appId`
2. `web/android/app/build.gradle`: `namespace` and `applicationId`
3. `web/android/app/src/main/java/app/tcglense/mobile/MainActivity.java`: the `package` line and
   the folders it sits in
4. `web/android/app/src/main/res/values/strings.xml`: `package_name` and `custom_url_scheme`
5. `web/ios/App/App.xcodeproj/project.pbxproj`: `PRODUCT_BUNDLE_IDENTIFIER`, twice
6. The server's `APP_AUTH_REDIRECT_URIS`

`git grep -n 'app\.tcglense\.mobile'` also finds the API's tests and examples, which can stay. The
callback scheme needs no edit of its own: the Android manifest and `Info.plist` take it from the
bundle id, and the SPA asks the shell. Keep the id lowercase, with a dot and no underscore, or the
server refuses the callback.

## Releasing

Steps for a person; the repository has no signing keys, Apple team or store accounts.

1. Decide the bundle id (above) and replace the placeholder icons and splash screens. They are
   Capacitor's defaults, in `web/android/app/src/main/res/` and
   `web/ios/App/App/Assets.xcassets/`.
2. Bump `web/package.json` as usual, then run `cap:sync` with the production `VITE_API_URL`.
3. Android: create an upload key and keep it out of the repository (`*.jks` and `*.keystore` are
   ignored). Build a signed bundle with Android Studio's **Generate Signed App Bundle**, and upload
   it to the Play Console. `versionCode` is derived from the version, so two uploads need two
   versions.
4. iOS: set the team in Xcode, raise the build number, then **Product → Archive** and upload.
5. Put the App Store's numeric id in `web/src/native/storePage.ts`, or iOS shows the update screen
   without a store button.
6. Raise `MIN_APP_VERSION` only once the version it names is available in both stores.

## What is and isn't tested

- **Unit tests** (`web/src/native/__tests__/`, `platform.spec.ts`, `auth.app.spec.ts`): every row of
  the refresh table, the sign-in screen and its callback, the update decision, the link classifier,
  the back button, exports and the credentials mode.
- **Built in CI:** the Android debug APK, by the `Mobile app` workflow. That shows the project
  compiles and packages, not that the app works.
- **Run by hand** in headless Chromium: the app build, served from another origin than a local API,
  with the native bridge stubbed. Covered sign-in with the app closed meanwhile, body-mode refresh
  and rotation, an offline start, a lost answer, sign-out, account deletion, exports, links, back,
  the update screen, the play socket's address, and the scanner's worker, WASM and language files.
  The nav drawer, the rail's full menu and the tab bar were checked there too, with emulated
  safe-area insets.
- **Never tried:** anything on a phone, an emulator or a simulator. That includes the real Keychain
  and Keystore, the browser handing the callback back, the camera, WASM in the platform webviews,
  the status bar and real safe areas, copying to the clipboard, and the page for an old web view.
- **Never built:** the iOS project. It was generated on Linux and edited by hand.

Things to check first on a device:

- **Sign-in on iOS** needs `crypto.subtle`, which exists only in a secure context. WebKit's source
  counts both `localhost` and a scheme served by the app as secure (`SecurityOrigin.cpp`,
  `shouldTreatAsPotentiallyTrustworthy`), but nobody has run it. Without it the app says so instead
  of failing silently.
- **Clipboard buttons** use `navigator.clipboard`, which has the same requirement.
- **Android stores the token asynchronously.** The secure-storage plugin saves with
  `SharedPreferences.apply()`, so a crash in the instant after a refresh can lose the new token and
  sign the user out.
- **The iOS Keychain outlives the app.** Someone who deletes and reinstalls it may still be signed
  in.

## Not built yet

- Push notifications (needs Firebase and Apple push credentials).
- Claimed `https://` links for the callback (`assetlinks.json`, `apple-app-site-association`),
  which close the gap a custom scheme leaves. They need the signing fingerprint and the Team ID.
- `ASWebAuthenticationSession` on iOS, which ties the callback to the app that asked for it.
- Store submission, including Apple's privacy manifest and a check of the "Donate" link in the
  footer against both stores' payment rules.
- A Content-Security-Policy for the packaged pages. Script injected there could read the refresh
  token, which on the site it can't.
- A server picker for self-hosted servers. A service worker is deliberately not planned.
