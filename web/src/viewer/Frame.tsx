import { useState, useEffect, useRef } from 'react'
import { post, Failure, type Session } from '../app/api'
import { ErrorNotice, Busy } from '../app/ui'
import SignIn from '../app/signin'

type Target = {submission_id: string} | {page_id: string, revision?: number} | {secret: string}
type Ticket = {ticket: string, url: string, revision: number|null, title: string, page_id: string, expires_at: string}

// The URL stays unchanged when an existing grant is renewed. Layout changes
// never replace the document or touch its sandboxed browsing context.
export function Frame({target, onGrant, signIn}: {
  target: Target, onGrant?: (grant: Ticket) => void, signIn?: () => void
}) {
  const [ticket, setTicket] = useState<Ticket>()
  const [error, setError] = useState<unknown>()
  const [attempt, setAttempt] = useState(0)
  const callbacks = useRef({onGrant, signIn})
  callbacks.current = {onGrant, signIn}
  const key = JSON.stringify(target)
  useEffect(() => {
    let stopped = false
    let timer: ReturnType<typeof setTimeout>
    setError(undefined)
    setTicket(undefined)
    function keepAlive(grant: Ticket) {
      const remaining = Date.parse(grant.expires_at) - Date.now()
      timer = setTimeout(() => {
        post<Ticket>('/views/renew', {ticket: grant.ticket}).then(updated => {
          if (!stopped) keepAlive(updated)
        }).catch(() => {
          if (!stopped) setError(new Error('Access expired or the page changed. Reload to check access.'))
        })
      }, Math.max(5000, remaining * 0.7))
    }
    post<Ticket>('secret' in target ? '/links/redeem' : '/views', target).then(grant => {
      if (stopped) return
      const src = new URL(grant.url)
      if (!['http:', 'https:'].includes(src.protocol) || src.origin === location.origin) throw new Error('Invalid content host.')
      setTicket(grant)
      callbacks.current.onGrant?.(grant)
      keepAlive(grant)
    }).catch(error => {
      if (stopped) return
      if (error instanceof Failure && error.status === 401 && callbacks.current.signIn) callbacks.current.signIn()
      else setError(error)
    })
    return () => {stopped = true; clearTimeout(timer)}
  }, [key, attempt])
  return <section className="frame">
    {!ticket && !error && <Busy>Opening page…</Busy>}
    <ErrorNotice error={error} retry={() => setAttempt(n => n+1)}/>
    {ticket && <iframe title={ticket.title} sandbox="allow-scripts allow-forms" referrerPolicy="no-referrer" src={ticket.url} />}
  </section>
}

// The raw secret never enters a query, return URL or request log. Preserve it
// just for this tab's Microsoft redirect, then consume it when sign-in returns.
export function LinkReader({session, accept, secret}: {session: Session|null, accept: (value: Session) => void, secret: string}) {
  const [needsLogin, setNeedsLogin] = useState(false)
  if (!secret) return <main className="sheet"><h1>Link unavailable</h1><p>Open the original link to try again.</p></main>
  if (needsLogin && !session) return <SignIn restricted accept={accept} />
  return <main className="standalone">
    <Frame key={session?.user_id} target={{secret}} onGrant={ticket => {
      document.title = ticket.title
    }} signIn={!session ? () => setNeedsLogin(true) : undefined}/>
  </main>
}
