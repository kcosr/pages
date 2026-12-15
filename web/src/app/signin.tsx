import { useState } from 'react'
import { BookOpenText, ArrowRight } from 'lucide-react'
import { microsoftStart, post, type Session } from './api'
import { ErrorNotice, HelpLink, useAction, useRead } from './ui'

export default function SignIn({
  accept,
  restricted,
  saveLink,
}: {
  accept: (user: Session) => void
  restricted?: boolean
  saveLink?: () => void
}) {
  const [login, setLogin] = useState('')
  const [password, setPassword] = useState('')
  const action = useAction()
  const { data, error, retry } = useRead<{ microsoft_enabled: boolean }>('/auth/options')
  const authError = new URLSearchParams(location.search).get('auth_error')
  return (
    <main className="signin scroll">
      <form
        className="stack"
        onSubmit={(e) => {
          e.preventDefault()
          void action.run(async () => {
            const user = await post<Session>('/session', { login, password })
            setPassword('')
            accept(user)
          })
        }}
      >
        <div className="brand">
          <BookOpenText size={30} />
          Pages
        </div>
        <h1>{restricted ? 'Open a shared page' : 'Sign in'}</h1>
        {restricted && <p>Use the account this page was shared with.</p>}
        <ErrorNotice error={error} retry={retry} />
        {authError && (
          <p role="alert" className="notice error">
            Microsoft sign-in could not be completed. Try again or ask your administrator for help.
          </p>
        )}
        {data?.microsoft_enabled && (
          <>
            <a href={microsoftStart()} onClick={() => saveLink?.()} className="button border">
              Sign in with Microsoft
            </a>
            <div className="or">or use a local account</div>
          </>
        )}
        <label>
          Username
          <input
            autoComplete="username"
            spellCheck={false}
            value={login}
            onChange={(e) => setLogin(e.target.value)}
            required
          />
        </label>
        <label>
          Password
          <input
            type="password"
            autoComplete="current-password"
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            required
          />
        </label>
        <ErrorNotice error={action.error} />
        <button className="primary" disabled={action.busy}>
          Sign in <ArrowRight />
        </button>
        <HelpLink article="start" />
      </form>
    </main>
  )
}
