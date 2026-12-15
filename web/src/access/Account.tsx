import { useState, type ReactNode } from 'react'
import { KeyRound, Plus, ShieldAlert } from 'lucide-react'
import { microsoftStart, mutate } from '../app/api'
import { useApp } from '../app/model'
import { CopyValue, Dialog, ErrorNotice, HelpLink, shortDate, useAction, useRead } from '../app/ui'

export function Toggle({
  checked,
  onChange,
  children,
  disabled,
}: {
  checked: boolean
  onChange: (value: boolean) => void
  children: ReactNode
  disabled?: boolean
}) {
  return (
    <label>
      <input type="checkbox" checked={checked} disabled={disabled} onChange={(e) => onChange(e.target.checked)} />
      <span>{children}</span>
    </label>
  )
}

type AgentToken = {
  id: string
  label: string
  kind: string
  ingress: string
  scopes: string[]
  project_ids: string[]
  issued_at: string
  last_used_at: string | null
  expires_at: string
  revoked_at: string | null
}
const scopes = [
  ['browse', 'Browse folders and titles'],
  ['source', 'Read published source and history'],
  ['submit', 'Submit drafts'],
  ['publish', 'Publish immediately when policy permits'],
  ['publish_shared', 'Publish to shared audiences'],
  ['organize', 'Create folders'],
] as const
function toggle<T>(old: T[], item: T, enabled: boolean) {
  return enabled ? [...old, item] : old.filter((x) => x !== item)
}
function Issue({ close, done }: { close: () => void; done: () => void }) {
  const { session, projects } = useApp()
  const [label, name] = useState('')
  const [ingress, route] = useState(session.direct_agents ? 'direct' : 'broker')
  const [discovery, discover] = useState(false)
  const [days, expire] = useState(7)
  const [secret, reveal] = useState('')
  const [ids, select] = useState<string[]>(session.project_id ? [session.project_id] : [])
  const [permissions, limit] = useState<string[]>(['browse', 'submit'])
  const action = useAction()
  function selectScope(scope: string, enable: boolean) {
    let next = toggle(permissions, scope, enable)
    if (enable && scope === 'publish_shared') next.push('publish')
    if (enable && next.includes('publish')) next.push('submit')
    if (!enable && scope === 'submit') next = next.filter((x) => x !== 'publish')
    if (!next.includes('publish')) next = next.filter((x) => x !== 'publish_shared')
    limit([...new Set(next)])
  }
  return (
    <Dialog title="Create agent token" close={close} locked={action.busy}>
      {secret ? (
        <div className="stack">
          <p>Copy this token now. Pages cannot show it again. Store it in your credential manager.</p>
          <CopyValue label="Agent token" value={secret} />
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
              if (
                !discovery &&
                ids.length > 1 &&
                !window.confirm('Grant access to all ' + ids.length + ' selected projects?')
              )
                return
              const result = await mutate<{ secret?: string }>('/account/tokens', {
                label,
                ingress,
                expires_days: days,
                kind: discovery ? 'discovery' : 'agent',
                project_ids: discovery ? [] : ids,
                scopes: discovery ? [] : permissions,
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
              value={label}
              onChange={(e) => name(e.target.value)}
              placeholder="Weekly reports"
            />
          </label>
          <div className="columns">
            <label>
              Route
              <select
                value={ingress}
                onChange={(e) => {
                  route(e.target.value)
                  discover(false)
                }}
              >
                {session.direct_agents && <option value="direct">Direct</option>}
                <option value="broker">Broker</option>
              </select>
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
          </div>
          {ingress === 'broker' && session.administrator && (
            <Toggle checked={discovery} onChange={discover}>
              Discovery only · tool definitions
            </Toggle>
          )}
          {!discovery && (
            <>
              {session.multi_user && (
                <div className="stack compact">
                  <h3>Projects</h3>
                  {projects.map((p) => (
                    <Toggle
                      key={p.id}
                      checked={ids.includes(p.id)}
                      onChange={(value) => select(toggle(ids, p.id, value))}
                    >
                      {p.name}
                    </Toggle>
                  ))}
                </div>
              )}
              <div className="stack compact">
                <h3>Permissions</h3>
                {scopes.map(([key, text]) => (
                  <Toggle key={key} checked={permissions.includes(key)} onChange={(v) => selectScope(key, v)}>
                    {text}
                  </Toggle>
                ))}
              </div>
              {permissions.includes('publish_shared') && (
                <p className="notice error">
                  <ShieldAlert />
                  This can publish directly to other people and live links when site policy allows.
                </p>
              )}
            </>
          )}
          <ErrorNotice error={action.error} />
          <div className="actions">
            <HelpLink article={ingress === 'broker' ? 'broker' : 'accounts'} />
            <button
              className="primary"
              disabled={action.busy || (!discovery && (!ids.length || !permissions.length))}
            >
              Create token
            </button>
          </div>
        </form>
      )}
    </Dialog>
  )
}

function ConnectionTest({ token, close }: { token: AgentToken; close: () => void }) {
  const managed = token.ingress === 'broker'
  return (
    <Dialog title="Test connection" close={close}>
      <div className="stack">
        <div className="stack compact">
          <strong className="grow">{token.label}</strong>
          <small>Token ID · {token.id}</small>
        </div>
        <p>
          {managed
            ? 'Save the new token in your personal Broker connection. Run this command with your agent’s Broker configuration.'
            : 'Save the new token in your agent’s private credential file. Run this command with its Pages URL and token file configured.'}
        </p>
        <CopyValue
          label="Connection test command"
          multiline
          value={`pages check-connection --via ${token.ingress} --token-id ${token.id} --json`}
        />
        <p>
          Look for <code>verified</code> set to <code>true</code> and <code>ingress</code> set to{' '}
          <code>{token.ingress}</code>. If the check fails, confirm the account, token and route before revoking
          the previous token.
        </p>
        <div className="actions">
          <HelpLink article={managed ? 'broker' : 'accounts'} />
          <button className="primary" onClick={close}>
            Done
          </button>
        </div>
      </div>
    </Dialog>
  )
}

function Tokens() {
  const { projects, refresh } = useApp()
  const tokens = useRead<{ items: AgentToken[] }>('/account/tokens')
  const [create, show] = useState(false)
  const [target, revoke] = useState<AgentToken>()
  const [testToken, test] = useState<AgentToken>()
  const [security, incident] = useState(false)
  const task = useAction()
  return (
    <section className="block stack">
      <div className="row wrap">
        <h2 className="grow">Agent tokens</h2>
        <button className="primary" onClick={() => show(true)}>
          <Plus />
          New token
        </button>
      </div>
      <small>
        For CLI, HTTP and MCP access. Rotate a token by creating its replacement and checking the connection before
        revoking the old one.
      </small>
      {tokens.status ??
        (tokens.data?.items.length ? (
          tokens.data.items.map((token) => {
            const remaining = Date.parse(token.expires_at) - Date.now()
            return (
              <div className="row block credential-row" key={token.id}>
                <KeyRound />
                <div className="grow">
                  <strong>{token.label}</strong> · {token.ingress}
                  <small>{token.kind === 'discovery' ? 'Discovery only' : token.scopes.join(', ')}</small>
                  <small>
                    {token.project_ids
                      .map((id) => projects.find((p) => p.id === id)?.name ?? 'Unavailable project')
                      .join(', ')}
                  </small>
                  <small>
                    Issued {shortDate(token.issued_at)} · Last used {shortDate(token.last_used_at)}
                  </small>
                  <small className={remaining < 86400000 ? 'danger' : ''}>
                    {token.revoked_at
                      ? 'Revoked ' + shortDate(token.revoked_at)
                      : remaining <= 0
                        ? 'Expired'
                        : 'Expires ' + shortDate(token.expires_at)}
                  </small>
                </div>
                {!token.revoked_at && remaining > 0 && (
                  <div className="token-actions">
                    {token.kind === 'agent' && (
                      <button className="border" onClick={() => test(token)}>
                        Test connection
                      </button>
                    )}
                    <button
                      className="danger border"
                      onClick={() => {
                        incident(false)
                        revoke(token)
                      }}
                    >
                      Revoke
                    </button>
                  </div>
                )}
              </div>
            )
          })
        ) : (
          <small>No tokens issued.</small>
        ))}
      {create && <Issue close={() => show(false)} done={tokens.retry} />}
      {testToken && <ConnectionTest token={testToken} close={() => test(undefined)} />}
      {target && (
        <Dialog title={'Revoke ' + target.label + '?'} close={() => revoke(undefined)} locked={task.busy}>
          <div className="stack">
            <p>Any agents using this token will lose access immediately.</p>
            <Toggle checked={security} onChange={incident}>
              Security incident · block pending proposals made using this token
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
              Drafts, revisions and Trash count toward each project you own. Reusing the same file in another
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
                    'Changing your password signs out all sessions and revokes agent tokens. Continue?',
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
