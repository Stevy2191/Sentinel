// The one way the UI talks to /api/v2. Every error becomes an ApiError with
// the server's own reason (its messages are written for people).

export class ApiError extends Error {
  constructor(
    /** HTTP status; 0 when the server could not be reached. */
    readonly status: number,
    readonly code: string,
    message: string,
    readonly fields: Record<string, string> = {},
    readonly requestId?: string,
  ) {
    super(message)
    this.name = 'ApiError'
  }
}

/** The change was not made: it waits for review (api/changes.rs). */
export class HeldError extends Error {
  constructor() {
    super('This change waits for review.')
    this.name = 'HeldError'
  }
}

/** On `window` when a change was kept for review: dialogs close, and the
 * review opens (`now`) or not (`later`). */
export const HELD = 'sentinel:held'
export type HeldEvent = CustomEvent<'now' | 'later'>

type Method = 'GET' | 'POST' | 'PUT' | 'PATCH' | 'DELETE'

interface ErrorBody {
  error?: { code?: string; message?: string; fields?: Record<string, string>; request_id?: string }
}

/** With `review`, a change that can wait is kept for review instead of made,
 * and this throws a `HeldError`. So it does when an administrator wants all
 * of them reviewed. */
export async function api<T>(method: Method, path: string, body?: unknown, signal?: AbortSignal, review?: 'now' | 'later'): Promise<T> {
  let res: Response
  try {
    res = await fetch(`/api/v2${path}`, {
      method,
      signal,
      credentials: 'same-origin',
      headers: { Accept: 'application/json', ...(body === undefined ? {} : { 'Content-Type': 'application/json' }), ...(review && { 'x-sentinel-review': '1' }) },
      body: body === undefined ? undefined : JSON.stringify(body),
    })
  } catch (e) {
    if (signal?.aborted) throw e
    throw new ApiError(0, 'unreachable', 'Sentinel cannot be reached. Check your connection, then try again.')
  }
  if (res.status === 204) return undefined as T
  const text = await res.text()
  let data: unknown
  try {
    data = text ? JSON.parse(text) : undefined
  } catch {
    // A proxy's HTML error page, for example.
    data = undefined
  }
  if (res.status === 202 && typeof data === 'object' && data !== null && 'held' in data) {
    window.dispatchEvent(new CustomEvent(HELD, { detail: review ?? 'now' }))
    throw new HeldError()
  }
  if (res.ok) return data as T
  const err = (data as ErrorBody | undefined)?.error
  throw new ApiError(
    res.status,
    err?.code ?? 'unexpected',
    err?.message ?? `The server answered with an error (${res.status}).`,
    err?.fields,
    err?.request_id ?? res.headers.get('x-request-id') ?? undefined,
  )
}

/** The session is over (or never started): time to sign in. */
export function isSignedOut(e: unknown): boolean {
  return e instanceof ApiError && e.status === 401 && (e.code === 'unauthorized' || e.code === 'mfa_required')
}

/** Worth trying again without the user changing anything. */
export function isTemporary(e: unknown): boolean {
  return e instanceof ApiError && (e.status === 0 || e.status === 502 || e.status === 503 || e.status === 504)
}
