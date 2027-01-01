import { shallowRef } from 'vue'
import { App } from '@capacitor/app'
import type { Router } from 'vue-router'
import { ApiError, getConfig } from '@/lib/api'
import { createAppSignIn, readAppCallback, type AppSignIn } from '@/lib/appSignIn'
import { siteOrigin } from '@/lib/siteUrl'
import { safeInternalPath } from '@/lib/utils'
import { useAuthStore } from '@/stores/auth'
import { closeBrowser, openInBrowser } from './browser'
import { secureValue } from './secureValue'

// Signing in through the system browser: open the site's `/cli-login`, wait for its callback
// (`<bundle id>:/auth/callback`), spend the code. The protocol is `lib/appSignIn.ts`; this is
// the part that remembers a sign-in while the user is away in the browser, including through the
// OS killing the app meanwhile.

export type SignInPhase =
  | { kind: 'idle' }
  /** Asking the server, before the browser opens. */
  | { kind: 'starting' }
  | { kind: 'waiting' }
  | { kind: 'finishing' }
  | { kind: 'failed'; message: string }

interface PendingSignIn extends AppSignIn {
  startedAt: number
  /** The page opened: `url`, or the sign-up page that leads to it. */
  browserUrl: string
  /** Where in the app to land afterwards. */
  returnTo: string | null
}

export const signInPhase = shallowRef<SignInPhase>({ kind: 'idle' })

/** Long enough to register, wait for the email and come back. */
const PENDING_TTL_MS = 24 * 60 * 60 * 1000

const pendingStore = secureValue('pending_sign_in')

async function readPending(): Promise<PendingSignIn | null> {
  const raw = await pendingStore.read().catch(() => null)
  if (!raw) return null
  try {
    const pending = JSON.parse(raw) as PendingSignIn
    const age = Date.now() - pending.startedAt
    return age >= 0 && age < PENDING_TTL_MS ? pending : null
  } catch {
    return null
  }
}

function fail(message: string): void {
  signInPhase.value = { kind: 'failed', message }
}

interface SignInOptions {
  returnTo?: string | null
  register?: boolean
}

// The start under way. Cancelling, a newer start and an answered callback each replace it, and a
// start that finds itself replaced stops there.
let current: symbol | null = null
let lastOptions: SignInOptions = {}

/** Open the browser on the site's sign-in page, or its sign-up page leading to it. */
export async function startSignIn(options: SignInOptions): Promise<void> {
  const attempt = Symbol('sign-in')
  current = attempt
  lastOptions = options
  signInPhase.value = { kind: 'starting' }
  try {
    if (!globalThis.crypto?.subtle) {
      fail('This device’s web view is too old to sign in securely. Update it and try again.')
      return
    }
    const redirectUri = `${(await App.getInfo()).id}:/auth/callback`
    const config = await getConfig()
    if (current !== attempt) return
    if (!config.app_auth_redirect_uris?.includes(redirectUri)) {
      fail('This server does not accept sign-ins from this app.')
      return
    }
    const origin = siteOrigin()
    const signIn = await createAppSignIn(origin, redirectUri)
    const pending: PendingSignIn = {
      ...signIn,
      startedAt: Date.now(),
      browserUrl: options.register ? signUpUrl(origin, signIn.url) : signIn.url,
      returnTo: safeInternalPath(options.returnTo),
    }
    if (current !== attempt) return
    await pendingStore.write(JSON.stringify(pending))
    if (current !== attempt) {
      // Cancelled during the write, which may have landed after the cancel cleared it.
      if (current === null) await pendingStore.clear()
      return
    }
    signInPhase.value = { kind: 'waiting' }
    await openInBrowser(pending.browserUrl)
  } catch (error) {
    if (current !== attempt) return
    fail(
      error instanceof ApiError || error instanceof TypeError
        ? 'The server could not be reached. Check your connection and try again.'
        : 'The browser could not be opened. Please try again.',
    )
  }
}

/** The sign-up page keeps `redirect` through the emailed link, so it ends on the sign-in page. */
function signUpUrl(origin: string, signInUrl: string): string {
  const consent = new URL(signInUrl)
  const register = new URL('/register', origin)
  register.searchParams.set('redirect', consent.pathname + consent.search)
  return register.toString()
}

/** Show the pending sign-in's page again. The same one: a fresh sign-in would replace the pending
 * `state`, and the link already emailed to somebody signing up carries the old one. */
export async function reopenSignIn(): Promise<void> {
  const pending = await readPending()
  if (signInPhase.value.kind !== 'waiting') return
  if (!pending) return startSignIn(lastOptions)
  await openInBrowser(pending.browserUrl).catch(() =>
    fail('The browser could not be opened. Please try again.'),
  )
}

export async function cancelSignIn(): Promise<void> {
  current = null
  signInPhase.value = { kind: 'idle' }
  await pendingStore.clear().catch(() => undefined)
}

// A cold start can report the same URL twice (the launch URL and the open event): one at a time,
// so the second finds nothing pending.
let tail: Promise<unknown> = Promise.resolve()

/** Handle a URL the app was opened with. Ignored unless it answers the pending sign-in. */
export function handleAppUrl(url: string, router: Router): Promise<void> {
  const run = tail.then(() => finishSignIn(url, router))
  tail = run.catch(() => undefined)
  return run
}

async function finishSignIn(url: string, router: Router): Promise<void> {
  const pending = await readPending()
  if (!pending) return
  const callback = readAppCallback(url, pending)
  if (callback.kind === 'unrelated') return

  // Answered, so spent: a repeat of this URL must find nothing.
  current = null
  await pendingStore.clear().catch(() => undefined)
  void closeBrowser()
  if (callback.kind === 'denied') {
    fail('Sign-in was cancelled.')
    return
  }
  signInPhase.value = { kind: 'finishing' }
  try {
    await useAuthStore().openAppSession({
      code: callback.code,
      codeVerifier: pending.codeVerifier,
      redirectUri: pending.redirectUri,
    })
  } catch (error) {
    fail(
      error instanceof ApiError && error.status === 401
        ? 'That sign-in has expired. Please start again.'
        : 'Sign-in could not be finished. Please try again.',
    )
    return
  }
  signInPhase.value = { kind: 'idle' }
  await router.replace(pending.returnTo ?? '/')
}
