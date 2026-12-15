import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useRef,
  useState,
  useId,
  type ReactNode,
  type ButtonHTMLAttributes,
  type RefCallback,
} from 'react'
import { createPortal } from 'react-dom'
import { CircleAlert, Check, X, Copy, ChevronDown, CircleHelp } from 'lucide-react'
import { Failure, get, microsoftStart, signOut, type List } from './api'

export function IconButton({
  label,
  children,
  ...props
}: ButtonHTMLAttributes<HTMLButtonElement> & { label: string }) {
  return (
    <button type="button" className="icon" aria-label={label} title={label} {...props}>
      {children}
    </button>
  )
}

export function HelpLink({ article }: { article: string }) {
  return (
    <a
      className="inline help-link"
      target="_blank"
      rel="noreferrer"
      href={'/help/' + article}
      title="Open guide in another tab"
    >
      <CircleHelp />
      Help
    </a>
  )
}

function Reauthenticate() {
  const task = useAction()
  return (
    <div>
      <button
        type="button"
        className="border"
        disabled={task.busy}
        onClick={() =>
          task.run(async () => {
            if (
              !window.confirm('Sign out now? Unsaved changes will be lost. Sign back in to return to this screen.')
            )
              return
            await signOut()
            window.dispatchEvent(new Event('pages:expired'))
          })
        }
      >
        Sign in again
      </button>
      {!!task.error && <small>Unable to sign out. Try again.</small>}
    </div>
  )
}

export function ErrorNotice({ error, retry }: { error: unknown; retry?: () => void }) {
  if (!error) return null
  return (
    <div className="notice error" role="alert">
      <CircleAlert />
      <div>
        {error instanceof Error ? error.message : String(error)}
        {error instanceof Failure && error.code === 'microsoft_sign_in_required' && (
          <p>
            <a href={microsoftStart()}>Sign in with Microsoft again</a>
          </p>
        )}
        {error instanceof Failure && error.status === 403 && error.code === 'reauthenticate' && <Reauthenticate />}
        {error instanceof Failure && error.requestId && <small>Request {error.requestId}</small>}
      </div>
      {retry && (
        <button type="button" onClick={retry}>
          Try again
        </button>
      )}
    </div>
  )
}

export function Busy({ children = 'Loading…' }: { children?: ReactNode }) {
  return (
    <p role="status" className="muted busy">
      {children}
    </p>
  )
}

const DialogStatus = createContext<RefCallback<HTMLDivElement> | null>(null)

export function ShellLayout({
  children,
  toast,
  message,
}: {
  children: ReactNode
  toast: string
  message: (text: string) => void
}) {
  // showModal makes everything outside the top dialog inert. Keep one notice in
  // its live region and return to the previous region when that dialog closes.
  const [regions, setRegions] = useState<HTMLDivElement[]>([])
  const register = useCallback((node: HTMLDivElement | null) => {
    if (!node) return
    setRegions((current) => [...current, node])
    return () => setRegions((current) => current.filter((region) => region !== node))
  }, [])
  const active = regions.at(-1)
  const notice = toast && <Toast text={toast} message={message} />
  return (
    <DialogStatus.Provider value={register}>
      <div className="app">
        {children}
        <div role="status" className="toast-region">
          {active ? createPortal(notice, active) : notice}
        </div>
      </div>
    </DialogStatus.Provider>
  )
}

function Toast({ text, message }: { text: string; message: (text: string) => void }) {
  const previous = useRef<HTMLElement | null>(null)
  const [focused, focus] = useState(false)
  const [hovered, hover] = useState(false)
  useEffect(() => {
    if (focused || hovered) return
    const timer = setTimeout(() => message(''), 3800)
    return () => clearTimeout(timer)
  }, [text, message, focused, hovered])
  return (
    <button
      type="button"
      className="toast"
      title="Dismiss notification"
      onClick={(e) => {
        if (e.currentTarget === document.activeElement) {
          const target = previous.current?.isConnected ? previous.current : e.currentTarget.closest('dialog')
          target?.focus({ preventScroll: true })
        }
        message('')
      }}
      onFocus={(e) => {
        previous.current = e.relatedTarget instanceof HTMLElement ? e.relatedTarget : null
        focus(true)
      }}
      onBlur={() => focus(false)}
      onPointerEnter={() => hover(true)}
      onPointerLeave={() => hover(false)}
    >
      {text}
      <X />
    </button>
  )
}

export function Dialog({
  title,
  close,
  children,
  large,
  locked,
}: {
  title: string
  close: () => void
  children: ReactNode
  large?: boolean
  locked?: boolean
}) {
  const id = useId()
  const ref = useRef<HTMLDialogElement>(null)
  const register = useContext(DialogStatus)
  useEffect(() => {
    const dialog = ref.current!
    const previous = document.activeElement
    dialog.showModal()
    return () => {
      dialog.close()
      if (previous instanceof HTMLElement && previous.isConnected) previous.focus({ preventScroll: true })
    }
  }, [])
  return (
    <dialog
      className={large ? 'large' : ''}
      ref={ref}
      aria-labelledby={id}
      onCancel={(e) => {
        e.preventDefault()
        if (!locked) close()
      }}
    >
      <header className="row">
        <h2 className="grow" id={id}>
          {title}
        </h2>
        <IconButton label="Close dialog" disabled={locked} onClick={close}>
          <X />
        </IconButton>
      </header>
      {children}
      {register && <div ref={register} role="status" className="toast-region" />}
    </dialog>
  )
}

export function CopyValue({ value, label, multiline }: { value: string; label: string; multiline?: boolean }) {
  const [message, setMessage] = useState('')
  const ref = useRef<HTMLInputElement | HTMLTextAreaElement>(null)
  const field = {
    className: 'grow mono',
    'aria-label': label,
    ref: (element: HTMLInputElement | HTMLTextAreaElement | null) => {
      ref.current = element
    },
    value,
    readOnly: true,
    onFocus: () => ref.current?.select(),
  }
  return (
    <div className="stack compact">
      <div className="row">
        {multiline ? <textarea {...field} rows={3} spellCheck={false} /> : <input {...field} />}
        <button
          type="button"
          className="border"
          onClick={async () => {
            try {
              await navigator.clipboard.writeText(value)
              setMessage('Copied')
            } catch {
              ref.current?.select()
              setMessage('Copy the selected text manually.')
            }
          }}
        >
          {message === 'Copied' ? <Check /> : <Copy />}Copy
        </button>
      </div>
      <small role="status">{message}</small>
    </div>
  )
}

export function useAction() {
  const pending = useRef(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<unknown>()
  async function run(callback: () => Promise<void>) {
    if (pending.current) return
    pending.current = true
    setBusy(true)
    setError(undefined)
    try {
      await callback()
    } catch (cause) {
      setError(cause)
    } finally {
      pending.current = false
      setBusy(false)
    }
  }
  return { run, busy, error, clear: () => setError(undefined) }
}

export function useDebounce(value: string, delay = 220) {
  const [result, setResult] = useState(value)
  useEffect(() => {
    const timer = setTimeout(() => setResult(value), delay)
    return () => clearTimeout(timer)
  }, [value, delay])
  return result
}

export function isTransient(error: unknown) {
  return (
    error instanceof TypeError ||
    (error instanceof Failure && (error.status >= 500 || error.status === 429 || error.status === 408))
  )
}
export function useRead<T>(path: string | null, change = 0, keepDuringOutage = false) {
  const [state, setState] = useState<{ path: string; change: number; data?: T; error?: unknown }>()
  const [attempt, setAttempt] = useState(0)
  useEffect(() => {
    if (!path) return setState(undefined)
    const abort = new AbortController()
    get<T>(path, abort.signal).then(
      (data) => {
        if (!abort.signal.aborted) setState({ path, change, data })
      },
      (error) => {
        if (abort.signal.aborted) return
        setState((previous) =>
          keepDuringOutage && isTransient(error) && previous?.path === path
            ? { path, change, data: previous.data, error }
            : { path, change, error },
        )
      },
    )
    return () => abort.abort()
  }, [path, change, attempt, keepDuringOutage])
  const current = path && state?.path === path ? state : undefined
  const retry = () => {
    if (!keepDuringOutage || !current?.data) setState(undefined)
    setAttempt((n) => n + 1)
  }
  return {
    ...current,
    refreshing: !!current && current.change !== change,
    retry,
    status:
      current?.error && !current.data ? (
        <ErrorNotice error={current.error} retry={retry} />
      ) : path && !current?.data ? (
        <Busy />
      ) : null,
  }
}

export function useList<T, Extra extends object = object>(path: string | null, change = 0) {
  type Result = List<T> & Extra
  const first = useRead<Result>(path, change)
  const more = useAction()
  const [rest, setRest] = useState<{ base: Result; items: T[]; next: string | null }>()
  const base = first.data
  const current = base === rest?.base ? rest : undefined
  const next = current ? current.next : base?.next_cursor
  const items = current?.items ?? base?.items ?? []
  const load = () =>
    more.run(async () => {
      if (!next || !path || !base) return
      const result = await get<Result>(
        path + (path.includes('?') ? '&' : '?') + 'cursor=' + encodeURIComponent(next),
      )
      setRest({ base, items: [...items, ...result.items], next: result.next_cursor })
    })
  return {
    ...first,
    items,
    more: next ? (
      <>
        <ErrorNotice error={more.error} />
        <button type="button" className="more" disabled={more.busy} onClick={load}>
          <ChevronDown />
          {more.busy ? 'Loading…' : 'Show more'}
        </button>
      </>
    ) : null,
  }
}

export function shortDate(value?: string | null) {
  return value
    ? new Intl.DateTimeFormat(undefined, {
        day: 'numeric',
        month: 'short',
        year: 'numeric',
        hour: 'numeric',
        minute: '2-digit',
      }).format(new Date(value))
    : '—'
}
export function bytes(size: number) {
  if (size < 1024) return size + ' B'
  return size < 1048576 ? (size / 1024).toFixed(1) + ' KiB' : (size / 1048576).toFixed(1) + ' MiB'
}
