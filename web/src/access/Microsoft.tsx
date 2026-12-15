import { useState } from 'react'
import { RefreshCw, Plus, X } from 'lucide-react'
import { post, mutate } from '../app/api'
import { useApp } from '../app/model'
import { ErrorNotice, HelpLink, IconButton, shortDate, useAction, useRead } from '../app/ui'
import { Toggle } from './Permissions'

type Mapping = { object_id: string; display_name: string; enabled: boolean; allow_sign_in: boolean }
type Settings = {
  enabled: boolean
  directory_enabled: boolean
  jit_provisioning: boolean
  external_membership_ttl: string
  directory_refresh_interval: string
  flow_ttl: string
  max_pending_flows: number
}
type Directory = {
  version: number
  tenant_id: string | null
  client_id: string | null
  source: 'off' | 'claims' | 'graph'
  configured: boolean
  settings: Settings
  groups: Mapping[]
  users: {
    user_id: string
    object_id: string
    display_name: string
    admission: string
    blocked_at: string | null
    source: string | null
    observed_at: string | null
    valid_until: string | null
    next_refresh_at: string | null
    last_attempt_at: string | null
    last_error_code: string | null
    stale: boolean
  }[]
}
const path = '/admin/directory'
function Configure({ initial, done }: { initial: Directory; done: () => void }) {
  const [tenant, setTenant] = useState(initial.tenant_id ?? '')
  const [client, setClient] = useState(initial.client_id ?? '')
  const [settings, set] = useState(initial.settings)
  const [groups, update] = useState(initial.groups)
  const [testId, select] = useState('')
  const [testResult, result] = useState<{ callback: string; matched_groups: string[] }>()
  const task = useAction()
  const change = (values: Partial<Settings>) => {
    set({ ...settings, ...values })
    result(undefined)
  }
  const never = settings.external_membership_ttl === 'never'
  const graph = settings.directory_enabled
  const config = { tenant_id: tenant || null, client_id: client || null }
  const edit = (i: number, fields: Partial<Mapping>) =>
    update(groups.map((g, n) => (i === n ? { ...g, ...fields } : g)))
  return (
    <form
      className="stack block"
      onSubmit={(e) => {
        e.preventDefault()
        void task.run(async () => {
          if (
            never &&
            !graph &&
            !window.confirm(
              'Removing someone from a Microsoft group may leave access in place indefinitely. Save without an expiry?',
            )
          )
            return
          if (
            initial.settings.enabled &&
            (!settings.enabled || initial.settings.directory_enabled !== graph) &&
            !window.confirm('Changing Microsoft sign-in or membership source can interrupt access. Continue?')
          )
            return
          await mutate(path, { version: initial.version, ...config, settings, groups }, 'PUT')
          done()
        })
      }}
    >
      <div className="row wrap">
        <h2 className="grow">Microsoft Entra</h2>
        <span className="tag">Source · {initial.source}</span>
        <HelpLink article="microsoft" />
      </div>
      {!initial.configured && (
        <p className="notice">
          Configure the certificate, private key and flow key on the server before enabling sign-in.
        </p>
      )}
      <Toggle
        checked={settings.enabled}
        onChange={(enabled) => change({ enabled, directory_enabled: enabled && graph })}
      >
        Microsoft sign-in
      </Toggle>
      <label>
        Tenant ID
        <input
          required={settings.enabled}
          readOnly={!!initial.tenant_id}
          value={tenant}
          onChange={(e) => {
            setTenant(e.target.value)
            result(undefined)
          }}
        />
      </label>
      <label>
        Application client ID
        <input
          required={settings.enabled}
          value={client}
          onChange={(e) => {
            setClient(e.target.value)
            result(undefined)
          }}
        />
      </label>
      <small>Web callback · {location.origin}/auth/microsoft/callback</small>
      <Toggle
        checked={graph}
        disabled={!settings.enabled}
        onChange={(directory_enabled) => change({ directory_enabled })}
      >
        Use Microsoft Graph to refresh accounts and security groups
      </Toggle>
      {graph ? (
        <>
          <small>
            Use application credentials with administrator consent. The worker updates memberships independently of
            browser sign-in.
          </small>
          <label>
            Refresh interval · 5m to 24h
            <input
              required
              value={settings.directory_refresh_interval}
              onChange={(e) => change({ directory_refresh_interval: e.target.value })}
            />
          </label>
        </>
      ) : (
        <>
          <small>
            Use the group IDs from sign-in. When a membership expires, the person must sign in again. No refresh
            credentials are stored.
          </small>
          <label>
            Membership lifetime · 15m to 24h
            <input
              required
              disabled={never}
              value={settings.external_membership_ttl}
              onChange={(e) => change({ external_membership_ttl: e.target.value })}
            />
          </label>
          <Toggle
            checked={never}
            onChange={(value) => {
              if (
                value &&
                !window.confirm(
                  'Access may remain indefinitely after removal from a Microsoft group. Use this setting?',
                )
              )
                return
              change({ external_membership_ttl: value ? 'never' : '8h' })
            }}
          >
            Never expire sign-in groups
          </Toggle>
          {never && (
            <p className="notice error">
              Group removal can leave access in place indefinitely until the next sign-in or an administrator
              intervenes.
            </p>
          )}
        </>
      )}
      <div className="columns">
        <label>
          Sign-in lifetime · 2m to 15m
          <input required value={settings.flow_ttl} onChange={(e) => change({ flow_ttl: e.target.value })} />
        </label>
        <label>
          Maximum pending sign-ins
          <input
            type="number"
            min="100"
            max="100000"
            required
            value={settings.max_pending_flows}
            onChange={(e) => change({ max_pending_flows: Number(e.target.value) })}
          />
        </label>
      </div>
      <Toggle checked={settings.jit_provisioning} onChange={(jit_provisioning) => change({ jit_provisioning })}>
        Create accounts on first sign-in for admitting groups
      </Toggle>
      <h3>Mapped security groups</h3>
      <small>
        Allow sign-in admits eligible users. Add a project or folder role separately to grant content access.
      </small>
      {groups.map((group, i) => (
        <div className="stack compact block" key={i}>
          <label>
            Group name
            <input
              required
              value={group.display_name}
              onChange={(e) => edit(i, { display_name: e.target.value })}
            />
          </label>
          <label>
            Group object ID
            <input
              required
              readOnly={i < initial.groups.length}
              value={group.object_id}
              onChange={(e) => edit(i, { object_id: e.target.value })}
            />
          </label>
          <div className="row wrap">
            <Toggle checked={group.enabled} onChange={(enabled) => edit(i, { enabled })}>
              Enabled
            </Toggle>
            <Toggle checked={group.allow_sign_in} onChange={(allow_sign_in) => edit(i, { allow_sign_in })}>
              Allow sign-in
            </Toggle>
            {i >= initial.groups.length && (
              <IconButton label="Remove mapping" onClick={() => update(groups.filter((g) => g !== group))}>
                <X />
              </IconButton>
            )}
          </div>
        </div>
      ))}
      <div className="row">
        <button
          className="border"
          type="button"
          onClick={() =>
            update([...groups, { object_id: '', display_name: '', enabled: true, allow_sign_in: false }])
          }
        >
          <Plus />
          Add mapping
        </button>
      </div>
      {graph && (
        <label>
          Test user object ID (optional)
          <input
            value={testId}
            onChange={(e) => {
              select(e.target.value)
              result(undefined)
            }}
          />
        </label>
      )}
      <ErrorNotice error={task.error} />
      {testResult && (
        <p className="notice success">
          Setup check passed · {testResult.callback} · {testResult.matched_groups.length} matching saved groups
        </p>
      )}
      <div className="actions">
        <button
          className="border"
          type="button"
          disabled={task.busy || !tenant || !client}
          onClick={() =>
            task.run(async () => {
              result(undefined)
              result(
                await post(path + '/test', {
                  ...config,
                  directory_enabled: graph,
                  object_id: (graph && testId) || undefined,
                }),
              )
            })
          }
        >
          Test setup
        </button>
        <button className="primary" disabled={task.busy}>
          Save Microsoft settings
        </button>
      </div>
    </form>
  )
}

function People({ data, refresh }: { data: Directory; refresh: () => void }) {
  const task = useAction()
  const [name, set] = useState('')
  const [objectId, setId] = useState('')
  return (
    <section className="stack block">
      <h2>Microsoft users</h2>
      <form
        className="stack"
        onSubmit={(e) => {
          e.preventDefault()
          void task.run(async () => {
            await mutate(path + '/invite', { display_name: name, object_id: objectId })
            set('')
            setId('')
            refresh()
          })
        }}
      >
        <label>
          Display name
          <input required value={name} onChange={(e) => set(e.target.value)} />
        </label>
        <label>
          User object ID
          <input required value={objectId} onChange={(e) => setId(e.target.value)} />
        </label>
        <div className="actions">
          <button className="border" disabled={task.busy}>
            Invite user
          </button>
        </div>
      </form>
      <ErrorNotice error={task.error} />
      {data.users.map((u) => (
        <section className="block stack compact" key={u.user_id}>
          <strong>
            {u.display_name} · {u.blocked_at ? 'Blocked' : u.stale ? 'Needs refresh' : 'Current'}
          </strong>
          <small>{u.object_id}</small>
          <small>
            Admission · {u.admission} · Source · {u.source ?? 'Awaiting sign-in'}
          </small>
          <small>
            Observed {shortDate(u.observed_at)} · Expires {shortDate(u.valid_until)}
          </small>
          {data.source === 'graph' && (
            <>
              <small>
                Last checked {shortDate(u.last_attempt_at)} · Next check {shortDate(u.next_refresh_at)}
              </small>
              <button
                className="border"
                disabled={task.busy}
                onClick={() =>
                  task.run(async () => {
                    await mutate(path + '/refresh', { user_id: u.user_id })
                    refresh()
                  })
                }
              >
                <RefreshCw />
                Refresh now
              </button>
            </>
          )}
          {u.last_error_code && <small className="danger">{u.last_error_code}</small>}
        </section>
      ))}
    </section>
  )
}

export default function Microsoft() {
  const { refresh } = useApp()
  const directory = useRead<Directory>(path)
  return (
    directory.status ??
    (directory.data && (
      <>
        <Configure
          initial={directory.data}
          key={directory.data.version}
          done={() => {
            directory.retry()
            refresh('Microsoft settings updated')
          }}
        />
        {directory.data.source !== 'off' && (
          <People
            data={directory.data}
            refresh={() => {
              directory.retry()
              refresh('Directory update requested')
            }}
          />
        )}
      </>
    ))
  )
}
