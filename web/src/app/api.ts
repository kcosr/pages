export type Session = {
  user_id: string
  display_name: string
  administrator: boolean
  multi_user: boolean
  csrf_token: string
  project_id: string | null
  microsoft?: { source: string | null; observed_at: string | null; valid_until: string | null } | null
  public_links: boolean
  index_text: boolean
  allow_empty_trash: boolean
  allow_api_tokens: boolean
  local_login: string | null
}

export type List<T> = { items: T[]; next_cursor: string | null }
type ErrorBody = { code: string; message: string; request_id?: string; retryable?: boolean }
export class Failure extends Error {
  status: number
  code: string
  requestId?: string
  constructor(status: number, problem: ErrorBody) {
    super(problem.message)
    this.status = status
    this.code = problem.code
    this.requestId = problem.request_id
  }
}

let session: Session | null = null
export function setCurrent(value: Session | null) {
  session = value
}

export function query(path: string, params: Record<string, string | number | null | boolean | undefined>) {
  const search = new URLSearchParams()
  for (const [name, value] of Object.entries(params)) {
    if (value != null && value !== '') search.set(name, String(value))
  }
  return search.size ? path + '?' + search : path
}

// Each operation uses the browser's one current credential. A peer tab can switch
// accounts, so writes include a token from this session and reads are discarded
// when the session changes while they are in flight.
async function request<T>(path: string, method: string, body?: object, signal?: AbortSignal): Promise<T> {
  const initial = session
  const headers = new Headers({ Accept: 'application/json' })
  if (body) headers.set('Content-Type', body instanceof Blob ? 'application/octet-stream' : 'application/json')
  if (method !== 'GET' && initial) headers.set('X-CSRF-Token', initial.csrf_token)
  const res = await fetch('/api/v1' + path, {
    // The URL is fixed to this origin and redirects are forbidden. CORS mode
    // keeps Origin on unsafe requests when no-referrer is set (WebKit/Firefox).
    method,
    headers,
    signal,
    mode: 'cors',
    credentials: 'same-origin',
    referrerPolicy: 'no-referrer',
    redirect: 'error',
    cache: 'no-store',
    body: body instanceof Blob ? body : body ? JSON.stringify(body) : undefined,
  })
  const data = res.status === 204 ? null : await res.json().catch(() => null)
  if (initial?.user_id !== session?.user_id) throw new Error('Your account changed. Try again.')
  if (!res.ok) {
    if (res.status === 401 && initial && path !== '/session' && !path.startsWith('/links/')) {
      window.dispatchEvent(new Event('pages:expired'))
    }
    throw new Failure(
      res.status,
      data?.error ?? { code: 'unavailable', message: 'Pages could not complete the request. Please try again.' },
    )
  }
  if (data === null && res.status !== 204) throw new Error('The server returned an unreadable result.')
  return data as T
}

export const get = <T>(path: string, signal?: AbortSignal) => request<T>(path, 'GET', undefined, signal)
export const post = <T = unknown>(path: string, data: object = {}) => request<T>(path, 'POST', data)
export const put = <T = unknown>(path: string, data: object) => request<T>(path, 'PUT', data)
export const signOut = () => request<void>('/session', 'DELETE')
export const upload = (id: string, bytes: Blob) => request('/uploads/' + id + '/bytes', 'PUT', bytes)

// Use the identical operation ID on a lost response. Never retry a known
// business error, particularly a stale activation or access change.
export async function mutate<T = unknown>(
  path: string,
  fields: object = {},
  method: 'POST' | 'PUT' | 'PATCH' = 'POST',
): Promise<T> {
  const body = { operation_id: crypto.randomUUID(), ...fields }
  try {
    return await request<T>(path, method, body)
  } catch (cause) {
    if (!(cause instanceof TypeError)) throw cause
    try {
      return await request<T>(path, method, body)
    } catch (again) {
      if (!(again instanceof TypeError)) throw again
      throw new Error('Connection lost. Check the result before trying again. Operation ' + body.operation_id)
    }
  }
}

export const microsoftStart = (path = location.pathname) => query('/auth/microsoft/start', { return_to: path })
