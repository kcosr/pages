import { useState } from 'react'
import { AppWindow, KeyRound, Plus } from 'lucide-react'
import { microsoftStart, mutate } from '../app/api'
import { useApp, type Project } from '../app/model'
import { CopyValue, Dialog, ErrorNotice, HelpLink, shortDate, useAction, useList, useRead } from '../app/ui'
import { Toggle, PermissionPicker, ProjectPicker, permissionLabel } from './Permissions'

type ApiToken = {
  id: string
  label: string
  scopes: string[]
  project_ids: string[]
  issued_at: string
  last_used_at: string | null
  expires_at: string
  revoked_at: string | null
}

function ProjectNames({ ids }: { ids: string[] }) {
  const { projects } = useApp()
  return (
    <small>{ids.map((id) => projects.find((p) => p.id === id)?.name ?? 'Unavailable project').join(', ')}</small>
  )
}

type Connection = {
  id: string
  name: string
  client_id: string
  resource: string
  scopes: string[]
  project_ids: string[]
  created_at: string
  expires_at: string
  last_used_at: string | null
}

function ConnectedApps() {
  const { message } = useApp()
  const path = '/account/connections'
  const connections = useRead<{ items: Connection[] }>(path)
  const [selected, select] = useState<Connection>()
  const task = useAction()
  const close = () => select(undefined)
  return (
    <section className="block stack">
      <div className="row">
        <h2 className="grow">Connected apps</h2>
        <HelpLink article="oauth" />
      </div>
      {connections.status ??
        (connections.data?.items.length ? (
          connections.data.items.map((app) => (
            <div className="row block credential-row connection-row" key={app.id}>
              <AppWindow />
              <div className="grow stack compact">
                <div>
                  <strong>{app.name}</strong>
                  <small>
                    Client ID · <code>{app.client_id}</code>
                  </small>
                  <small>
                    Resource · <bdi dir="ltr">{app.resource}</bdi>
                  </small>
                </div>
                <div>
                  <ProjectNames ids={app.project_ids} />
                  <small>{app.scopes.map(permissionLabel).join(' · ')}</small>
                </div>
                <div>
                  <small>
                    Connected {shortDate(app.created_at)} · Last used {shortDate(app.last_used_at)}
                  </small>
                  <small>Expires {shortDate(app.expires_at)}</small>
                </div>
              </div>
              <button
                className="border danger"
                onClick={() => {
                  task.clear()
                  select(app)
                }}
              >
                Disconnect
              </button>
            </div>
          ))
        ) : (
          <small>
            No connected apps. Start in an app that supports OAuth and select the projects it can access here in
            Pages.
          </small>
        ))}
      {selected && (
        <Dialog title={'Disconnect ' + selected.name + '?'} close={close} locked={task.busy}>
          <div className="stack">
            <p>
              This ends the selected connection immediately and blocks first activation of versions it saved. To
              reconnect, authorize the app again.
            </p>
            <div>
              <strong>{selected.name}</strong>
              <small>{selected.resource}</small>
              <ProjectNames ids={selected.project_ids} />
              <small>Connected {shortDate(selected.created_at)}</small>
            </div>
            <ErrorNotice error={task.error} />
            <div className="actions">
              <button onClick={close} disabled={task.busy}>
                Cancel
              </button>
              <button
                className="primary danger"
                disabled={task.busy}
                onClick={() =>
                  task.run(async () => {
                    await mutate(path + '/' + selected.id + '/revoke')
                    close()
                    connections.retry()
                    message('App disconnected')
                  })
                }
              >
                Disconnect app
              </button>
            </div>
          </div>
        </Dialog>
      )}
    </section>
  )
}

function Issue({ close, done }: { close: () => void; done: () => void }) {
  const { session } = useApp()
  const projects = useList<Project>(session.multi_user ? '/projects?limit=100' : null)
  const [label, name] = useState('')
  const [days, expire] = useState(7)
  const [secret, reveal] = useState('')
  const [ids, select] = useState<string[]>(session.project_id ? [session.project_id] : [])
  const [permissions, limit] = useState<string[]>(['browse', 'submit'])
  const action = useAction()
  return (
    <Dialog title="Create API token" close={close} locked={action.busy}>
      {secret ? (
        <div className="stack">
          <p>Copy this token now. Pages cannot show it again. Store it in your credential manager.</p>
          <CopyValue label="API token" value={secret} />
          <button className="primary" onClick={close}>
            Done
          </button>
        </div>
      ) : (
        <form
          className="stack"
          onSubmit={(e) => {
            e.preventDefault()
            void action.run(async () => {
              if (ids.length > 1 && !window.confirm('Grant access to all ' + ids.length + ' selected projects?'))
                return
              const result = await mutate<{ secret?: string }>('/account/tokens', {
                label,
                expires_days: days,
                project_ids: ids,
                scopes: permissions,
              })
              done()
              if (!result.secret)
                throw new Error(
                  'The token was issued but the secret is unavailable. Revoke the token and create a new one.',
                )
              reveal(result.secret)
            })
          }}
        >
          <label>
            Token name
            <input
              required
              autoFocus
              maxLength={100}
              value={label}
              onChange={(e) => name(e.target.value)}
              placeholder="Weekly reports"
            />
          </label>
          <label>
            Expiry in days
            <input
              required
              type="number"
              min="1"
              max="90"
              value={days}
              onChange={(e) => expire(Number(e.target.value))}
            />
          </label>
          {session.multi_user &&
            (projects.status ?? (
              <>
                <ProjectPicker projects={projects.items} selected={ids} onChange={select} />
                {projects.more}
              </>
            ))}
          <PermissionPicker selected={permissions} onChange={limit} />
          <ErrorNotice error={action.error} />
          <div className="actions">
            <HelpLink article="accounts" />
            <button
              className="primary"
              disabled={
                action.busy ||
                !label.trim() ||
                !ids.length ||
                !permissions.length ||
                (session.multi_user && !ids.every((id) => projects.items.some((p) => p.id === id)))
              }
            >
              Create token
            </button>
          </div>
        </form>
      )}
    </Dialog>
  )
}

function Tokens() {
  const { refresh, session } = useApp()
  const tokens = useRead<{ items: ApiToken[] }>('/account/tokens')
  const [create, show] = useState(false)
  const [target, revoke] = useState<ApiToken>()
  const [security, incident] = useState(false)
  const task = useAction()
  return (
    <section className="block stack">
      <div className="row wrap">
        <h2 className="grow">API tokens</h2>
        {session.allow_api_tokens && (
          <button className="primary" onClick={() => show(true)}>
            <Plus />
            New token
          </button>
        )}
      </div>
      <small>
        {session.allow_api_tokens
          ? 'For tools that require a manual token. Give each tool its own token and only the permissions it needs.'
          : 'Your administrator has disabled API tokens. You can still review or revoke existing tokens.'}
      </small>
      {tokens.status ??
        (tokens.data?.items.length ? (
          tokens.data.items.map((token) => {
            const remaining = Date.parse(token.expires_at) - Date.now()
            return (
              <div className="row block credential-row" key={token.id}>
                <KeyRound />
                <div className="grow">
                  <strong>{token.label}</strong>
                  <small>{token.scopes.map(permissionLabel).join(' · ')}</small>
                  <ProjectNames ids={token.project_ids} />
                  <small>
                    Issued {shortDate(token.issued_at)} · Last used {shortDate(token.last_used_at)}
                  </small>
                  <small className={remaining < 86400000 ? 'danger' : ''}>
                    {token.revoked_at
                      ? 'Revoked ' + shortDate(token.revoked_at)
                      : remaining <= 0
                        ? 'Expired'
                        : (session.allow_api_tokens ? '' : 'Suspended · ') +
                          'Expires ' +
                          shortDate(token.expires_at)}
                  </small>
                </div>
                {!token.revoked_at && remaining > 0 && (
                  <button
                    className="danger border"
                    onClick={() => {
                      task.clear()
                      incident(false)
                      revoke(token)
                    }}
                  >
                    Revoke
                  </button>
                )}
              </div>
            )
          })
        ) : (
          <small>No tokens issued.</small>
        ))}
      {create && session.allow_api_tokens && <Issue close={() => show(false)} done={tokens.retry} />}
      {target && (
        <Dialog title={'Revoke ' + target.label + '?'} close={() => revoke(undefined)} locked={task.busy}>
          <div className="stack">
            <p>Any agents using this token will lose access immediately.</p>
            <Toggle checked={security} onChange={incident}>
              Security incident · block first activation of versions saved using this token
            </Toggle>
            <ErrorNotice error={task.error} />
            <div className="actions">
              <button onClick={() => revoke(undefined)}>Cancel</button>
              <button
                className="primary danger"
                disabled={task.busy}
                onClick={() =>
                  task.run(async () => {
                    await mutate('/account/tokens/' + target.id + '/revoke', { security })
                    revoke(undefined)
                    tokens.retry()
                    refresh('Token revoked')
                  })
                }
              >
                Revoke token
              </button>
            </div>
          </div>
        </Dialog>
      )}
    </section>
  )
}

function StorageUsage() {
  const [expanded, show] = useState(false)
  const usage = useRead<{
    projects: { id: string; name: string; bytes: number }[]
    project_limit: number
    reserved_bytes: number
    upload_count: number
    upload_limit: number
    upload_slots: number
  }>(expanded ? '/account/usage' : null)
  function size(n: number) {
    return n < 1024
      ? n + ' bytes'
      : n < 1024 * 1024
        ? (n / 1024).toFixed(1) + ' KiB'
        : (n / 1048576).toFixed(1) + ' MiB'
  }
  return (
    <details className="block" onToggle={(e) => show(e.currentTarget.open)}>
      <summary>Storage and uploads</summary>
      {usage.status ??
        (usage.data && (
          <div className="stack block">
            <small>
              Drafts, versions and Trash count toward each project you own. Reusing the same file in another
              package counts again.
            </small>
            {usage.data.projects.map((p) => (
              <div key={p.id}>
                <strong>{p.name}</strong> · {size(p.bytes)} of {size(usage.data!.project_limit)}
              </div>
            ))}
            <p>
              Reserved for uploads · {size(usage.data.reserved_bytes)} of {size(usage.data.upload_limit)} ·{' '}
              {usage.data.upload_count} of {usage.data.upload_slots} slots
            </p>
            <button className="border" onClick={usage.retry}>
              Refresh storage
            </button>
          </div>
        ))}
    </details>
  )
}
export default function Account() {
  const { session } = useApp()
  const [current, old] = useState('')
  const [password, set] = useState('')
  const task = useAction()
  return (
    <div className="sheet narrow stack">
      <div className="row">
        <h1 className="grow">Account</h1>
        <HelpLink article="accounts" />
      </div>
      <div>
        <h2>{session.display_name}</h2>
        <small>
          {session.local_login ?? 'Microsoft Entra'}
          {session.administrator ? ' · Administrator' : ''}
        </small>
      </div>
      {session.microsoft && (
        <small>
          Membership source · {session.microsoft.source ?? 'Unknown'} · Checked{' '}
          {shortDate(session.microsoft.observed_at)} · Expires {shortDate(session.microsoft.valid_until)}
        </small>
      )}
      {!session.local_login && (
        <a className="button border" href={microsoftStart()}>
          Sign in with Microsoft again
        </a>
      )}
      <ConnectedApps />
      <Tokens />
      {session.local_login && (
        <details className="block">
          <summary>Change password</summary>
          <form
            className="stack block"
            onSubmit={(e) => {
              e.preventDefault()
              void task.run(async () => {
                if (
                  !window.confirm(
                    'Changing your password signs out all sessions, disconnects apps and revokes API tokens. Continue?',
                  )
                )
                  return
                await mutate('/account/password', { current_password: current, password })
                location.replace('/')
              })
            }}
          >
            <label>
              Current password
              <input
                type="password"
                autoComplete="current-password"
                required
                value={current}
                onChange={(e) => old(e.target.value)}
              />
            </label>
            <label>
              New password
              <input
                type="password"
                autoComplete="new-password"
                minLength={12}
                required
                value={password}
                onChange={(e) => set(e.target.value)}
              />
            </label>
            <ErrorNotice error={task.error} />
            <div className="actions">
              <button className="primary" disabled={task.busy}>
                Change password
              </button>
            </div>
          </form>
        </details>
      )}
      <StorageUsage />
    </div>
  )
}
