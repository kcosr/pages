import { useState, useEffect, useRef } from 'react'
import { post, Failure, type Session } from '../app/api'
import { ErrorNotice, Busy, isTransient } from '../app/ui'
import SignIn from '../app/signin'

type Target = { submission_id: string } | { page_id: string; version_no?: number } | { secret: string }
type Ticket = {
  ticket: string
  url: string
  version_no: number | null
  title: string
  page_id: string
  expires_at: string
}

// The URL stays unchanged when an existing grant is renewed. Layout changes
// never replace the document or touch its sandboxed browsing context.
export function Frame({
  target,
  onGrant,
  signIn,
  head,
}: {
  target: Target
  head?: number | null
  onGrant?: (grant: Ticket) => void
  signIn?: () => void
}) {
  const [ticket, setTicket] = useState<Ticket>()
  const [error, setError] = useState<unknown>()
  const [attempt, setAttempt] = useState(0)
  const [outdated, setOutdated] = useState(false)
  const callbacks = useRef({ onGrant, signIn })
  callbacks.current = { onGrant, signIn }
  const key = JSON.stringify(target)
  useEffect(() => {
    let stopped = false
    let timer: ReturnType<typeof setTimeout>, deadline: ReturnType<typeof setTimeout>
    setOutdated(false)
    setError(undefined)
    setTicket(undefined)
    function keepAlive(grant: Ticket) {
      function expire() {
        if (stopped) return
        stopped = true
        clearTimeout(timer)
        clearTimeout(deadline)
        setTicket(undefined)
        setOutdated(false)
        setError(new Error('Access expired or the page changed. Reload to check access.'))
      }
      clearTimeout(deadline)
      const remaining = Date.parse(grant.expires_at) - Date.now()
      if (!Number.isFinite(remaining) || remaining <= 0) return expire()
      // Keep a separate deadline in case the renewal request never completes.
      deadline = setTimeout(expire, remaining)
      let backoff = 1000
      const renew = () => {
        post<Ticket>('/views/renew', { ticket: grant.ticket })
          .then((updated) => {
            if (!stopped) keepAlive(updated)
          })
          .catch((error) => {
            if (stopped) return
            if (error instanceof Failure && error.status === 409 && error.code === 'active_version_changed') {
              // A different active version stops renewal. Keep already rendered bytes and
              // form state until the reader chooses to replace the document.
              clearTimeout(deadline)
              setOutdated(true)
            } else if (isTransient(error)) {
              timer = setTimeout(renew, backoff)
              backoff = Math.min(15000, backoff * 2)
            } else expire()
          })
      }
      timer = setTimeout(renew, Math.max(500, remaining * 0.7))
    }
    post<Ticket>('secret' in target ? '/links/redeem' : '/views', target)
      .then((grant) => {
        if (stopped) return
        const src = new URL(grant.url)
        if (!['http:', 'https:'].includes(src.protocol) || src.origin === location.origin)
          throw new Error('Invalid content host.')
        setTicket(grant)
        callbacks.current.onGrant?.(grant)
        keepAlive(grant)
      })
      .catch((error) => {
        if (stopped) return
        if (error instanceof Failure && error.status === 401 && callbacks.current.signIn)
          callbacks.current.signIn()
        else setError(error)
      })
    return () => {
      stopped = true
      clearTimeout(timer)
      clearTimeout(deadline)
    }
  }, [key, attempt])
  const changed = !!ticket?.version_no && !!head && head !== ticket.version_no
  return (
    <section className="frame">
      {!ticket && !error && <Busy>Opening page…</Busy>}
      <ErrorNotice error={error} retry={() => setAttempt((n) => n + 1)} />
      {(changed || outdated) && (
        <div className="row version-banner">
          <span className="grow">
            The active version changed.
            {outdated && ' Save your input before opening it. Additional files may no longer load.'}
          </span>
          <button type="button" onClick={() => setAttempt((n) => n + 1)}>
            {outdated ? 'Open latest' : 'Reload'}
          </button>
        </div>
      )}
      {ticket && (
        <iframe
          title={ticket.title}
          sandbox="allow-scripts allow-forms"
          referrerPolicy="no-referrer"
          src={ticket.url}
        />
      )}
    </section>
  )
}

// The raw secret never enters a query, return URL or request log. Preserve it
// just for this tab's Microsoft redirect, then consume it when sign-in returns.
export function LinkReader({
  session,
  accept,
  secret,
}: {
  session: Session | null
  accept: (value: Session) => void
  secret: string
}) {
  const [needsLogin, setNeedsLogin] = useState(false)
  if (!secret)
    return (
      <main className="sheet">
        <h1>Link unavailable</h1>
        <p>Open the original link to try again.</p>
      </main>
    )
  if (needsLogin && !session)
    return (
      <SignIn
        restricted
        accept={accept}
        saveLink={() => {
          try {
            sessionStorage.setItem('linkForLogin', JSON.stringify({ secret, until: Date.now() + 15 * 60000 }))
          } catch {
            /* A storage-free login can continue by opening the original link again. */
          }
        }}
      />
    )
  return (
    <main className="standalone">
      <Frame
        key={session?.user_id}
        target={{ secret }}
        onGrant={(ticket) => {
          document.title = ticket.title
        }}
        signIn={!session ? () => setNeedsLogin(true) : undefined}
      />
    </main>
  )
}
