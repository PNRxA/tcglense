import { announceMaintenance, MAINTENANCE_ERROR_CODE } from '@/lib/maintenance'
import { isNativeApp } from '@/lib/platform'

// Empty base -> relative '/api/...' URLs, which go through the Vite dev proxy in
// dev and are same-origin in production. Override with VITE_API_URL if needed.
export const API_URL = import.meta.env.VITE_API_URL ?? ''

/**
 * Whether a request may carry cookies. The website needs its refresh cookie; the packaged app
 * must never ask for one: its origin is refused `Access-Control-Allow-Credentials`, so the
 * browser would throw the answer away.
 */
function credentialsMode(requested: RequestCredentials = 'include'): RequestCredentials {
  return isNativeApp() ? 'omit' : requested
}

/** Error thrown for non-2xx responses, carrying the server message and HTTP status. */
export class ApiError extends Error {
  readonly status: number
  readonly code?: string

  constructor(message: string, status: number, code?: string) {
    super(message)
    this.name = 'ApiError'
    this.status = status
    this.code = code
  }
}

/** Build the common API error and publish the one global response code the app shell handles. */
export function apiErrorFromPayload(
  payload: unknown,
  status: number,
  fallbackMessage = `Request failed with status ${status}`,
): ApiError {
  const body = payload as { error?: unknown; code?: unknown } | null
  const code = typeof body?.code === 'string' ? body.code : undefined
  const message = typeof body?.error === 'string' ? body.error : fallbackMessage
  if (status === 503 && code === MAINTENANCE_ERROR_CODE) announceMaintenance()
  return new ApiError(message, status, code)
}

/** Read a raw file endpoint's error response through the same JSON error path. */
export async function apiErrorFromResponse(
  response: Response,
  fallbackMessage?: string,
): Promise<ApiError> {
  let payload: unknown = null
  try {
    payload = await response.json()
  } catch {
    // Proxies may return HTML or an empty body. The status fallback remains useful.
  }
  return apiErrorFromPayload(payload, response.status, fallbackMessage)
}

interface RequestOptions {
  method?: string
  body?: unknown
  token?: string | null
  /**
   * A raw request body (e.g. a `File`/`Blob` for a CSV upload) sent as-is instead of
   * JSON. When set, `body` is ignored and no JSON `Content-Type` is added — pass
   * `contentType` to set one. A `Blob`/`File` is re-readable, so it survives the auth
   * store's single 401-refresh retry.
   */
  rawBody?: BodyInit | null
  /** Content-Type for a `rawBody` upload (e.g. `'text/csv'`). Ignored without `rawBody`. */
  contentType?: string
  /**
   * Caller abort signal (e.g. a vue-query cancellation). Honored on any method; when
   * a deadline applies it is composed with the client's timeout. A caller-initiated abort
   * re-throws the original `AbortError` untouched (so vue-query swallows its own
   * cancellation); a timeout-abort surfaces as `ApiError('Request timed out', 408)`.
   */
  signal?: AbortSignal
  /**
   * Let the request outlive its page (fetch keepalive). Used by the refresh POST so
   * a rotation's Set-Cookie still lands when the user navigates away mid-request —
   * an undelivered rotated cookie strands the browser on a dead token. Keepalive
   * caps the request body at 64KB, so only give it to small/bodyless requests.
   */
  keepalive?: boolean
  /**
   * Extra request headers, for the few endpoints keyed by something other than the
   * session (the play table's per-seat token rides `X-Play-Seat`). Never `Authorization`
   * or `Content-Type` — those stay owned by `token` / the body handling above.
   */
  headers?: Record<string, string>
  /**
   * Optional whole-request deadline. GETs default to 60s; non-GETs remain
   * unbounded unless a caller opts in (large imports/uploads deliberately do
   * not share the short auth deadline).
   */
  timeoutMs?: number
  /** Browser HTTP-cache policy. Runtime config opts out explicitly so focus checks
   * always reach the origin even when the SPA shell/assets came from a cache. */
  cache?: RequestCache
  /**
   * Whether the browser may attach and store cookies. `'include'` (the refresh cookie) unless
   * a caller manages its own refresh token (`appSession.ts`), which passes `'omit'`. Always
   * `'omit'` in the packaged app (`credentialsMode`).
   */
  credentials?: RequestCredentials
}

/**
 * Encode the shared list-endpoint query params in one place. Keys are emitted in a fixed
 * order (page, page_size, limit, q, sort, dir, set, include_related, name, drop,
 * bulk_max_cents, min_copies, max_copies, finish) and falsy values are skipped (a 0 page,
 * empty query, or false flag drops out). Returns '' or a leading `?…` string.
 */
export function listQuery(params: {
  page?: number
  pageSize?: number
  q?: string
  sort?: string
  dir?: string
  set?: string
  includeRelated?: boolean
  name?: string
  drop?: string
  bulkMaxCents?: number
  limit?: number
  /** Holdings listings only (issue #677): keep rows holding at least this many copies. */
  minCopies?: number
  /** Holdings listings only: keep rows holding at most this many copies. */
  maxCopies?: number
  /** Holdings listings only: which counter the copy bounds read (`any`/`regular`/`foil`). */
  finish?: string
}): string {
  const search = new URLSearchParams()
  if (params.page) search.set('page', String(params.page))
  if (params.pageSize) search.set('page_size', String(params.pageSize))
  if (params.limit) search.set('limit', String(params.limit))
  if (params.q) search.set('q', params.q)
  if (params.sort) search.set('sort', params.sort)
  if (params.dir) search.set('dir', params.dir)
  if (params.set) search.set('set', params.set)
  if (params.includeRelated) search.set('include_related', 'true')
  if (params.name) search.set('name', params.name)
  if (params.drop) search.set('drop', params.drop)
  // A bulk cutoff of 0 is meaningful (nothing counts as bulk), so guard on presence
  // rather than truthiness — unlike the other params above.
  if (params.bulkMaxCents != null) search.set('bulk_max_cents', String(params.bulkMaxCents))
  // A copy bound of 0 is meaningful too ("hold none of this finish"), so both guard on
  // presence rather than truthiness.
  if (params.minCopies != null) search.set('min_copies', String(params.minCopies))
  if (params.maxCopies != null) search.set('max_copies', String(params.maxCopies))
  if (params.finish) search.set('finish', params.finish)
  const qs = search.toString()
  return qs ? `?${qs}` : ''
}

/**
 * Fetch a file endpoint and return its bytes.
 *
 * File responses can't go through `request` (which reads the body as text and parses it
 * as JSON, hiding the raw bytes), so every export endpoint needs this shape instead:
 * fetch, throw `ApiError` on a non-2xx, hand back the blob. Throwing rather than
 * resolving is load-bearing for the authed callers — it's what lets the auth store's
 * single 401-refresh-and-retry fire (a bare `fetch` resolves on 401 and would skip it).
 *
 * `token` is optional: the collection and deck exports are per-user and pass one, the
 * card-search export is a public catalog read and doesn't. The credentials mode is
 * `request`'s either way — a public read simply has no cookie to act on.
 */
export async function requestBlob(path: string, token?: string): Promise<Blob> {
  const response = await fetch(`${API_URL}${path}`, {
    headers: token ? { Authorization: `Bearer ${token}` } : undefined,
    credentials: credentialsMode(),
  })
  if (!response.ok) {
    throw await apiErrorFromResponse(response, `Export failed with status ${response.status}`)
  }
  return response.blob()
}

export async function request<T>(path: string, options: RequestOptions = {}): Promise<T> {
  const isRaw = options.rawBody != null
  const method = options.method ?? 'GET'
  const headers: Record<string, string> = {}
  // JSON bodies default to a JSON Content-Type; a raw upload sets its own (or none).
  if (isRaw) {
    if (options.contentType) headers['Content-Type'] = options.contentType
  } else {
    headers['Content-Type'] = 'application/json'
  }
  if (options.token) {
    headers.Authorization = `Bearer ${options.token}`
  }
  if (options.headers) {
    for (const [name, value] of Object.entries(options.headers)) {
      if (name.toLowerCase() === 'authorization' || name.toLowerCase() === 'content-type') continue
      headers[name] = value
    }
  }

  // GET requests get a 60s ceiling; selected non-GET callers (notably auth) can opt into
  // a shorter one. Everything else stays unbounded so a large CSV import on a slow uplink
  // can survive. Compose the deadline with the caller's own signal by hand — Safari <17.4
  // lacks AbortSignal.any/AbortSignal.timeout. The timer is always cleared in `finally`.
  const callerSignal = options.signal
  const timeoutMs = options.timeoutMs ?? (method === 'GET' ? 60_000 : undefined)
  let signal = callerSignal
  let timeoutId: ReturnType<typeof setTimeout> | undefined
  let onCallerAbort: (() => void) | undefined
  let timedOut = false
  if (timeoutMs !== undefined) {
    const controller = new AbortController()
    signal = controller.signal
    timeoutId = setTimeout(() => {
      timedOut = true
      controller.abort()
    }, timeoutMs)
    if (callerSignal) {
      if (callerSignal.aborted) {
        controller.abort()
      } else {
        onCallerAbort = () => controller.abort()
        callerSignal.addEventListener('abort', onCallerAbort)
      }
    }
  }

  try {
    const response = await fetch(`${API_URL}${path}`, {
      method,
      headers,
      // Send/receive the httpOnly refresh cookie (tcglense_refresh) by default.
      credentials: credentialsMode(options.credentials),
      cache: options.cache,
      keepalive: options.keepalive,
      signal,
      body: isRaw
        ? options.rawBody
        : options.body === undefined
          ? undefined
          : JSON.stringify(options.body),
    })

    // 204 No Content and other empty bodies have nothing to parse; tolerate
    // non-JSON bodies (e.g. a proxy error page) rather than throwing on parse.
    const text = await response.text()
    let data: unknown = null
    if (text) {
      try {
        data = JSON.parse(text)
      } catch {
        data = null
      }
    }

    if (!response.ok) {
      throw apiErrorFromPayload(data, response.status)
    }

    return (data ?? undefined) as T
  } catch (err) {
    // A timeout-abort becomes a non-retryable 408 (the retry policy's 4xx rule) so
    // views surface their error state; a caller-initiated abort re-throws untouched so
    // vue-query can swallow its own cancellation instead of seeing an ApiError.
    if (timedOut) {
      throw new ApiError('Request timed out', 408)
    }
    throw err
  } finally {
    if (timeoutId !== undefined) clearTimeout(timeoutId)
    if (onCallerAbort) callerSignal?.removeEventListener('abort', onCallerAbort)
  }
}
