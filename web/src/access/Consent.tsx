import { useEffect, useState } from 'react'
import { BookOpenText, Check, ShieldAlert } from 'lucide-react'
import { Failure, post, type Session } from '../app/api'
import { type Project } from '../app/model'
import { ErrorNotice, HelpLink, shortDate, useAction, useList, useRead } from '../app/ui'
import { permissionLabel, ProjectPicker } from './Permissions'

type Request = {
  id: string
  name: string
  client_id: string
  client_type: 'public' | 'confidential'
  redirect_uri: string
  resource: string
  scopes: string[]
  expires_at: string
}

// Use the destination presented to the user. The decision adds response
// parameters to that address, so the origin, path and existing query must match.
function complete(original: string, returned: string) {
  const expected = new URL(original)
  const callback = new URL(returned)
  if (
    !['https:', 'http:'].includes(callback.protocol) ||
    expected.origin !== callback.origin ||
    expected.pathname !== callback.pathname ||
    callback.username ||
    callback.password ||
    callback.hash ||
    (expected.search && !callback.search.startsWith(expected.search + '&'))
  )
    throw new Error('The return address changed. Restart the connection from the app.')
  location.replace(callback.href)
}

function Unavailable({ message }: { message: string }) {
  return (
    <>
      <h1>Connection request unavailable</h1>
      <ErrorNotice error={message} />
      <p>Start a new connection in the app and use the same browser to finish signing in.</p>
      <a href="/account">Open Account and tokens</a>
    </>
  )
}

function Review({ request, session }: { request: Request; session: Session }) {
  const projects = useList<Project>('/projects?limit=100')
  const [selected, choose] = useState(session.project_id ? [session.project_id] : [])
  const task = useAction()
  const [returning, leave] = useState(false)
  const busy = task.busy || returning
  const callback = new URL(request.redirect_uri)
  const approveReady =
    selected.length > 0 && selected.every((id) => projects.items.some((project) => project.id === id))
  if (task.error instanceof TypeError || (task.error instanceof Failure && task.error.code === 'commit_unknown')) {
    return <Unavailable message="Pages could not confirm your choice. Check Connected apps before trying again." />
  }
  if (task.error instanceof Failure && task.error.status === 404) {
    return <Unavailable message="The request expired or the selected projects changed." />
  }
  function decide(approve: boolean) {
    if (busy || (approve && !approveReady)) return
    void task.run(async () => {
      // A decision consumes the authorization request. Never submit it twice
      // automatically, even if the response was lost.
      const result = await post<{ redirect_uri: string }>('/oauth/requests/' + request.id, {
        approve,
        project_ids: approve ? selected : [],
      })
      complete(request.redirect_uri, result.redirect_uri)
      leave(true)
    })
  }
  return (
    <>
      <div className="stack compact">
        <h1>
          Connect <bdi>{request.name}</bdi> to Pages?
        </h1>
        <p>
          Signed in as <strong>{session.display_name}</strong>{' '}
          <span className="sub">({session.local_login ?? 'Microsoft Entra'})</span>
        </p>
      </div>
      <div className="app-details">
        <strong>
          Return to <bdi dir="ltr">{callback.origin}</bdi>
        </strong>
        <small dir="ltr">{request.redirect_uri}</small>
        <small>
          Client ID · <code>{request.client_id}</code> ·{' '}
          {request.client_type === 'public' ? 'Public' : 'Confidential'}
        </small>
        <small>
          Resource · <bdi dir="ltr">{request.resource}</bdi>
        </small>
      </div>
      <fieldset className="permissions stack compact">
        <legend>Permissions</legend>
        <ul className="requested">
          {request.scopes.map((scope) => (
            <li key={scope}>
              <Check />
              {permissionLabel(scope)}
            </li>
          ))}
        </ul>
        {request.scopes.includes('activate') && (
          <p className="notice error">
            <ShieldAlert />
            If policy allows, this app can activate its own new versions. Readers and live links will see the
            changes.
          </p>
        )}
      </fieldset>
      {projects.status ?? (
        <>
          <ProjectPicker projects={projects.items} selected={selected} onChange={choose} />
          {projects.more}
        </>
      )}
      <p>
        Only approve an app you trust. Your permissions and activation rules still apply. The app can keep access
        for up to 30 days. You can disconnect it in Account and tokens.
      </p>
      <ErrorNotice error={task.error} />
      <div className="actions consent-actions">
        <small className="grow">Request expires {shortDate(request.expires_at)}</small>
        <button className="border" disabled={busy} onClick={() => decide(false)}>
          Deny access
        </button>
        <button className="primary" disabled={busy || !approveReady} onClick={() => decide(true)}>
          Allow access
        </button>
      </div>
      {busy && <small role="status">Returning to the app…</small>}
    </>
  )
}

export default function Consent({ session }: { session: Session }) {
  const requestId = /^\/authorize\/([a-f0-9]{8}-(?:[a-f0-9]{4}-){3}[a-f0-9]{12})$/i.exec(location.pathname)?.[1]
  const request = useRead<Request>(requestId ? '/oauth/requests/' + requestId : null)
  useEffect(() => {
    document.title = 'Authorize an app · Pages'
  }, [])
  return (
    <main className="consent scroll">
      <section className="stack">
        <div className="row">
          <div className="brand grow">
            <BookOpenText />
            Pages
          </div>
          <HelpLink article="oauth" />
        </div>
        {!requestId || (request.error instanceof Failure && request.error.status === 404) ? (
          <Unavailable message="This request has expired, was already handled or belongs to another browser." />
        ) : (
          (request.status ?? (request.data && <Review request={request.data} session={session} />))
        )}
      </section>
    </main>
  )
}
