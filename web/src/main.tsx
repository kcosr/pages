import { createRoot } from 'react-dom/client'
import { lazy, Suspense, useEffect, useState } from 'react'
import { Failure, get, setCurrent, type Session } from './app/api'
import { Busy, ErrorNotice } from './app/ui'
import SignIn from './app/signin'
import { LinkReader } from './viewer/Frame'
import './app/styles.css'

const Help = lazy(() => import('./help/Help'))
const link = location.pathname === '/s'
const help = /^\/help(?:\/|$)/.test(location.pathname)
function readLink() {
  if (!link) return ''
  const fragment = location.hash.slice(1)
  history.replaceState(null, '', '/s')
  let pending = ''
  try {
    pending = sessionStorage.getItem('linkForLogin') ?? ''
    sessionStorage.removeItem('linkForLogin')
  } catch { /* Basic viewing also works with storage disabled. */ }
  return fragment || pending
}
const secret = readLink()

function App() {
  const [session, setSession] = useState<Session | null>()
  const [error, setError] = useState<unknown>()
  function accept(next: Session | null) {
    setCurrent(next)
    setSession(next)
  }
  useEffect(() => {
    const expire = () => accept(null)
    function check() {
      get<Session>('/session').then(accept).catch(cause => {
        if (cause instanceof Failure && (cause.status === 401 || cause.status === 403)) expire()
        else setError(cause)
      })
    }
    check()
    window.addEventListener('pages:expired', expire)
    window.addEventListener('focus', check)
    return () => {
      window.removeEventListener('pages:expired', expire)
      window.removeEventListener('focus', check)
    }
  }, [])
  if (error) return <ErrorNotice error={error} retry={() => location.reload()}/>
  if (session === undefined) return <Busy />
  if (link) return <LinkReader session={session} accept={accept} secret={secret} />
  if (!session) return <SignIn accept={accept}/>
  return <main className="sheet"><a className="inline" href="/help">Pages user guide</a></main>
}

createRoot(document.getElementById('root')!).render(help ? <Suspense fallback={<Busy />}><Help/></Suspense> : <App/>)
