import { computed, ref } from 'vue'
import { useRoute } from 'vue-router'
import { ApiError, decideOAuthAuthorize, previewOAuthAuthorize } from '@/lib/api'
import type {
  OAuthAuthorizePreview,
  OAuthAuthorizeRequest,
  OAuthAuthorizeResponse,
  OAuthDecision,
} from '@/lib/api/generated'
import { leaveSite } from '@/lib/externalNavigation'
import {
  authorizeParamsFromQuery,
  requestsWrite,
  safeClientRedirect,
  type OAuthAccessChoice,
} from '@/lib/oauthConsent'
import { useAuthedMutation, useAuthedQuery } from '@/lib/queries'

// The OAuth consent page's engine (`/oauth/authorize`, views/OAuthAuthorizeView.vue): relay
// the authorization request to the server's preview, show what it describes, and send the
// user's decision. The rules it keeps (docs/invariants.md § "OAuth authorization server"):
//
// - it never decides on its own — no auto-approve, not even for an app approved before;
// - a 400 (unknown app / unregistered redirect URI) is an error page, never a redirect;
// - nothing navigates without a click: a client error the server reports to the app
//   (`kind: "redirect"` — bad scope, PKCE, …) is the `client-error` phase, shown in place,
//   and its `redirect_to` is followed only when the user clicks "Return to …" (client
//   registration is open, so an automatic hop would make this page an open redirector);
// - every navigation goes through `safeClientRedirect` (http/https only) to a URL the
//   server returned — nothing is ever composed here;
// - one decision per page: a second click while one is in flight (or after it landed)
//   is ignored, so a double click can't mint two codes (the "Return to …" click shares it).

/** Which screen the consent page shows. */
export type OAuthConsentPhase =
  | 'loading'
  | 'consent'
  | 'client-error' // the app's request is wrong: shown in place, return only on a click
  | 'leaving'
  | 'invalid' // 400: bad client / redirect URI (or an unusable redirect) — no redirect
  | 'disabled' // 404: the feature is off on this instance
  | 'error' // network / 5xx / anything else: retryable

const INVALID_RETURN_ADDRESS = "The app's return address isn't a web address we can send you to."

export function useOAuthAuthorize() {
  const route = useRoute()
  const params = computed(() => authorizeParamsFromQuery(route.query))

  const previewOptions = {
    queryKey: ['oauth-authorize-preview', params],
    queryFn: (token: string) => previewOAuthAuthorize(token, params.value),
    // A consent screen must not change under the user: fetch once, never in the
    // background, and don't keep the answer around after the page is gone. (The
    // global retry policy already skips 4xx.)
    staleTime: Infinity,
    gcTime: 0,
    refetchOnWindowFocus: false,
    refetchOnReconnect: false,
  }
  const preview = useAuthedQuery<OAuthAuthorizePreview>(previewOptions)

  const decideMutation = useAuthedMutation<OAuthAuthorizeResponse, OAuthAuthorizeRequest>({
    mutationFn: (token, body) => decideOAuthAuthorize(token, body),
  })

  /** A failure discovered after the preview loaded (a decision's 400/404, a bad URL). */
  const failure = ref<{ phase: 'invalid' | 'disabled'; message: string } | null>(null)
  const leaving = ref(false)
  /** The decision in flight, set synchronously on click (before any await). */
  const pending = ref<OAuthDecision | null>(null)
  /** A decision the server accepted — nothing more may be sent from this page. */
  const decided = ref(false)
  const decisionError = ref<string | null>(null)

  const consent = computed(() => {
    const data = preview.data.value
    return data?.kind === 'consent' ? data : null
  })
  /** A client error the server would report to the app (untrusted text — render as text). */
  const clientError = computed(() => {
    const data = preview.data.value
    return data?.kind === 'redirect' ? data : null
  })
  const wantsWrite = computed(() => requestsWrite(consent.value?.scopes ?? []))
  /** The access level granted on approve, when the app asked for write (default: all). */
  const access = ref<OAuthAccessChoice>('read write')

  const busy = computed(() => pending.value !== null || decided.value || leaving.value)

  function leaveFor(target: string) {
    const safe = safeClientRedirect(target)
    if (safe === null) {
      failure.value = { phase: 'invalid', message: INVALID_RETURN_ADDRESS }
      return
    }
    leaving.value = true
    leaveSite(safe)
  }

  /** The user's explicit choice to report a client error back to the app. */
  function returnToApp() {
    if (busy.value || clientError.value === null) return
    leaveFor(clientError.value.redirect_to)
  }

  const previewStatus = computed(() => {
    const err = preview.error.value
    return err instanceof ApiError ? err.status : 0
  })

  const phase = computed<OAuthConsentPhase>(() => {
    if (failure.value) return failure.value.phase
    if (leaving.value) return 'leaving'
    if (preview.data.value)
      return preview.data.value.kind === 'consent' ? 'consent' : 'client-error'
    if (preview.isError.value) {
      if (previewStatus.value === 400) return 'invalid'
      if (previewStatus.value === 404) return 'disabled'
      return 'error'
    }
    return 'loading'
  })

  /** The server's explanation for an invalid link (untrusted text — render as text). */
  const errorMessage = computed(() => {
    if (failure.value) return failure.value.message
    const err = preview.error.value
    return err instanceof ApiError ? err.message : null
  })

  async function decide(decision: OAuthDecision) {
    if (busy.value || consent.value === null) return
    pending.value = decision
    decisionError.value = null
    try {
      const body: OAuthAuthorizeRequest = { ...params.value, decision }
      if (decision === 'approve' && wantsWrite.value) body.granted_scope = access.value
      const res = await decideMutation.mutateAsync(body)
      decided.value = true
      leaveFor(res.redirect_to)
    } catch (err) {
      const status = err instanceof ApiError ? err.status : 0
      if (status === 400) {
        failure.value = { phase: 'invalid', message: (err as ApiError).message }
      } else if (status === 404) {
        failure.value = { phase: 'disabled', message: '' }
      } else {
        decisionError.value =
          err instanceof ApiError && status < 500
            ? err.message
            : 'Something went wrong sending your answer. Please try again.'
      }
    } finally {
      pending.value = null
    }
  }

  return {
    phase,
    consent,
    clientError,
    errorMessage,
    wantsWrite,
    access,
    busy,
    pending,
    decisionError,
    approve: () => decide('approve'),
    deny: () => decide('deny'),
    returnToApp,
    retry: () => preview.refetch(),
  }
}
