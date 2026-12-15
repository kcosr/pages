import { useState } from 'react'
import { Plus, RefreshCw, X } from 'lucide-react'
import { mutate } from '../app/api'
import { useApp } from '../app/model'
import { Dialog, ErrorNotice, HelpLink, IconButton, useAction, useRead } from '../app/ui'
import { Activity } from './Activity'
import { Toggle } from './Permissions'
import Microsoft from './Microsoft'
import OAuthClients from './OAuthClients'
import { Picker, type Principal } from './Sharing'

type Policy = { policy_version: number; allow_team_activation: boolean }
type Site = {
  access_version: number
  public_links: boolean
  allow_api_tokens: boolean
  index_text: boolean
  allow_empty_trash: boolean
  index_count: number
  index_total: number
  index_errors: number
  active_public_links: number
  active_api_tokens: number
}
type User = {
  id: string
  password_reset_allowed: boolean
  display_name: string
  local_login: string | null
  administrator: boolean
  disabled: boolean
  version: number
  blocked: boolean
  suspended_project_id: string | null
  object_id?: string
}
type Group = {
  id: string
  display_name: string
  source: 'local' | 'entra'
  disabled: boolean
  version: number
  member_ids: string[]
  project_count: number
}

function TeamPolicy({ policy, done }: { policy: Policy; done: () => void }) {
  const [next, set] = useState(policy)
  const task = useAction()
  return (
    <form
      className="stack block"
      onSubmit={(e) => {
        e.preventDefault()
        void task.run(async () => {
          await mutate('/admin/activation-policy', next, 'PUT')
          done()
        })
      }}
    >
      <div className="row">
        <h2 className="grow">Agent activation</h2>
        <HelpLink article="publishing" />
      </div>
      <Toggle
        checked={next.allow_team_activation}
        onChange={(allow_team_activation) => set({ ...next, allow_team_activation })}
      >
        Allow agent activation in shared projects
      </Toggle>
      <p>
        {next.allow_team_activation
          ? 'Owners can let authorized agents activate their own saved versions.'
          : 'Only people can activate versions in shared projects. Agents can still save versions.'}
      </p>
      <small>
        Personal projects follow their own activation policy. Saving a version never automatically changes what
        readers see.
      </small>
      <ErrorNotice error={task.error} />
      <div className="actions">
        <button
          className="primary"
          disabled={task.busy || next.allow_team_activation === policy.allow_team_activation}
        >
          Save activation policy
        </button>
      </div>
    </form>
  )
}
function SiteSettings({ site, done, reload }: { site: Site; done: () => void; reload: () => void }) {
  const [values, set] = useState(site)
  const effects = [
    site.public_links &&
      !values.public_links &&
      'Revoke ' +
        site.active_public_links +
        ' active public link' +
        (site.active_public_links === 1 ? '' : 's') +
        '.',
    site.allow_api_tokens &&
      !values.allow_api_tokens &&
      'Block ' + site.active_api_tokens + ' active API token' + (site.active_api_tokens === 1 ? '' : 's') + '.',
    !site.allow_api_tokens &&
      values.allow_api_tokens &&
      site.active_api_tokens > 0 &&
      'Restore access for ' +
        site.active_api_tokens +
        ' unexpired API token' +
        (site.active_api_tokens === 1 ? '' : 's') +
        '.',
  ].filter(Boolean)
  const task = useAction()
  return (
    <form
      className="stack block"
      onSubmit={(e) => {
        e.preventDefault()
        void task.run(async () => {
          if (effects.length && !window.confirm(effects.join('\n') + '\nSave these changes?')) return
          const { access_version, public_links, allow_api_tokens, index_text, allow_empty_trash } = values
          await mutate(
            '/admin/settings',
            { access_version, public_links, allow_api_tokens, index_text, allow_empty_trash },
            'PUT',
          )
          done()
        })
      }}
    >
      <h2>Site settings</h2>
      <Toggle
        checked={values.allow_api_tokens}
        onChange={(allow_api_tokens) => set({ ...values, allow_api_tokens })}
      >
        Allow API tokens
        <small>
          Users can create and use manual tokens. Turning this off suspends them. OAuth connections stay available.{' '}
          {site.allow_api_tokens ? 'Active' : 'Suspended'} API tokens · {site.active_api_tokens}
        </small>
      </Toggle>
      <Toggle checked={values.public_links} onChange={(public_links) => set({ ...values, public_links })}>
        Allow anyone with the link
        <small>
          Owners can create view-only public links. Turning this off revokes public links. Active public links ·{' '}
          {site.active_public_links}
        </small>
      </Toggle>
      <Toggle checked={values.index_text} onChange={(index_text) => set({ ...values, index_text })}>
        Index active page text
        <small>People can search visible text in pages they are allowed to open.</small>
      </Toggle>
      {site.index_text && (
        <div className="row">
          <small>
            Indexed {site.index_count} of {site.index_total} active pages
          </small>
          <IconButton label="Refresh index progress" onClick={reload}>
            <RefreshCw />
          </IconButton>
        </div>
      )}
      {site.index_text && site.index_errors > 0 && (
        <p className="notice error" role="status">
          Text indexing failed on {site.index_errors} {site.index_errors === 1 ? 'page' : 'pages'}. Pages will
          retry automatically. If this continues, ask the operator to check indexing and database logs.
        </p>
      )}
      <Toggle
        checked={values.allow_empty_trash}
        onChange={(allow_empty_trash) => set({ ...values, allow_empty_trash })}
      >
        Enable Empty Trash
        <small>Owners can permanently remove their project's trash after a fresh sign-in and confirmation.</small>
      </Toggle>
      {effects.length > 0 && <p className="notice error">{effects.join(' ')}</p>}
      <ErrorNotice error={task.error} />
      <div className="actions">
        <button className="primary" disabled={task.busy}>
          Save site settings
        </button>
      </div>
    </form>
  )
}

type ServiceStatus = {
  version: string
  executable_sha256: string | null
  migration: number
  required_migration: number
  database_ready: boolean
  microsoft: 'off' | 'claims' | 'graph' | 'configuration_required'
  graph_failures: number
}

const microsoftMode = {
  off: 'Off',
  claims: 'Sign-in groups',
  graph: 'Microsoft Graph',
  configuration_required: 'Check registration and keys',
}

function Diagnostics() {
  const { data, status, retry } = useRead<ServiceStatus>('/admin/diagnostics')
  const { session } = useApp()
  return (
    <section className="stack block">
      <div className="row wrap">
        <h2 className="grow">Service diagnostics</h2>
        <button className="border" onClick={retry}>
          <RefreshCw /> Refresh diagnostics
        </button>
        <HelpLink article="accounts" />
      </div>
      {status ??
        (data && (
          <>
            <div className="stack compact">
              <strong>Pages {data.version}</strong>
              <small>SHA-256 of the executable serving this request</small>
              <code className="build-digest">{data.executable_sha256 ?? 'Unavailable'}</code>
            </div>
            <dl className="dependencies">
              <dt>PostgreSQL</dt>
              <dd>{data.database_ready ? 'Ready' : 'Check database readiness'}</dd>
              <dt>Database migrations</dt>
              <dd>
                {data.migration} installed · {data.required_migration} required
              </dd>
              {session.multi_user && (
                <>
                  <dt>Microsoft Entra</dt>
                  <dd>{microsoftMode[data.microsoft]}</dd>
                  {data.microsoft === 'graph' && (
                    <>
                      <dt>Accounts with refresh errors</dt>
                      <dd>{data.graph_failures}</dd>
                    </>
                  )}
                </>
              )}
            </dl>
            <small>These checks reflect the current server’s configuration and database state.</small>
          </>
        ))}
    </section>
  )
}

function Settings() {
  const { refresh, updateSession, session } = useApp()
  const policy = useRead<Policy>(session.multi_user ? '/admin/activation-policy' : null)
  const site = useRead<Site>('/admin/settings')
  return (
    <>
      {policy.status ??
        (policy.data && (
          <TeamPolicy
            policy={policy.data}
            done={() => {
              policy.retry()
              refresh('Activation policy saved')
            }}
          />
        ))}
      {site.status ??
        (site.data && (
          <SiteSettings
            site={site.data}
            reload={site.retry}
            done={() => {
              site.retry()
              void updateSession()
              refresh('Site settings saved')
            }}
          />
        ))}
    </>
  )
}

function Person({ user, close, done }: { user?: User; close: () => void; done: () => void }) {
  const { session } = useApp()
  const [name, set] = useState(user?.display_name ?? '')
  const [login, type] = useState('')
  const [password, change] = useState('')
  const [admin, grant] = useState(user?.administrator ?? false)
  const [disabled, disable] = useState(user?.disabled ?? false)
  const [resume, restore] = useState(false)
  const self = user?.id === session.user_id
  const task = useAction()
  return (
    <Dialog title={user ? 'Edit user' : 'Create local user'} close={close} locked={task.busy}>
      <form
        className="stack"
        onSubmit={(e) => {
          e.preventDefault()
          void task.run(async () => {
            if (
              user &&
              !window.confirm(
                'Apply changes to ' +
                  user.display_name +
                  '? Disabling or resetting a password ends existing sessions and revokes tokens.',
              )
            )
              return
            if (user)
              await mutate(
                '/admin/users/' + user.id,
                {
                  version: user.version,
                  display_name: name !== user.display_name ? name : undefined,
                  password: password || undefined,
                  administrator: admin !== user.administrator ? admin : undefined,
                  disabled: disabled !== user.disabled ? disabled : undefined,
                  resume_personal: resume || undefined,
                },
                'PATCH',
              )
            else
              await mutate('/admin/users', {
                display_name: name,
                local_login: login,
                password,
                administrator: admin,
              })
            done()
          })
        }}
      >
        <label>
          Display name
          <input required value={name} onChange={(e) => set(e.target.value)} />
        </label>
        {!user && (
          <label>
            Username
            <input autoComplete="off" required value={login} onChange={(e) => type(e.target.value)} />
          </label>
        )}
        {(!user || (user.password_reset_allowed && !self)) && (
          <label>
            {user ? 'Reset password (optional)' : 'Password'}
            <input
              required={!user}
              type="password"
              autoComplete="new-password"
              minLength={12}
              value={password}
              onChange={(e) => change(e.target.value)}
            />
            <small>Use at least 12 characters.</small>
          </label>
        )}
        <Toggle checked={admin} disabled={self} onChange={grant}>
          Site administrator
        </Toggle>
        {user && (
          <Toggle checked={disabled} disabled={self} onChange={disable}>
            Disable account
          </Toggle>
        )}
        {user?.blocked && (
          <p className="notice error">
            Microsoft has blocked this account. Local changes cannot lift the directory block.
          </p>
        )}
        {user?.suspended_project_id && !disabled && !user.blocked && (
          <Toggle checked={resume} onChange={restore}>
            Restore personal project access
            <small>Revoked links remain revoked.</small>
          </Toggle>
        )}
        <ErrorNotice error={task.error} />
        <div className="actions">
          <button className="primary" disabled={task.busy}>
            {user ? 'Save changes' : 'Create user'}
          </button>
        </div>
      </form>
    </Dialog>
  )
}

function Users() {
  const { refresh } = useApp()
  const list = useRead<{ items: User[] }>('/admin/users')
  const [target, edit] = useState<User | 'new'>()
  return (
    <section className="stack block">
      <div className="row wrap">
        <h2 className="grow">Users</h2>
        <button className="primary" onClick={() => edit('new')}>
          <Plus />
          New local user
        </button>
      </div>
      <small>
        Invite Microsoft users under Microsoft Entra. Accounts only see content through membership or explicit
        sharing.
      </small>
      {list.status ??
        list.data?.items.map((user) => (
          <div className="row role-row" key={user.id}>
            <div className="grow">
              <strong>{user.display_name}</strong>
              {user.administrator && <span className="tag">Administrator</span>}
              <small>
                {user.local_login ?? 'Microsoft Entra'}
                {user.disabled && ' · Disabled'}
                {user.blocked && ' · Blocked'}
                {user.suspended_project_id && ' · Personal project suspended'}
              </small>
            </div>
            <button className="border" aria-label={'Edit ' + user.display_name} onClick={() => edit(user)}>
              Edit
            </button>
          </div>
        ))}
      {target && (
        <Person
          user={target === 'new' ? undefined : target}
          close={() => edit(undefined)}
          done={() => {
            edit(undefined)
            list.retry()
            refresh('User saved')
          }}
        />
      )}
    </section>
  )
}

function GroupEdit({
  initial,
  kind,
  done,
  close,
}: {
  initial?: Group
  kind: 'local' | 'details' | 'members'
  done: () => void
  close: () => void
}) {
  const [name, set] = useState(initial?.display_name ?? '')
  const [disabled, disable] = useState(initial?.disabled ?? false)
  const [ids, select] = useState(initial?.member_ids ?? [])
  const people = useRead<{ items: User[] }>('/admin/users')
  const task = useAction()
  const old = initial?.member_ids ?? []
  const added = ids.filter((id) => !old.includes(id))
  const removed = old.filter((id) => !ids.includes(id))
  const display = (id: string) => people.data?.items.find((user) => user.id === id)?.display_name ?? id
  return (
    <Dialog title={initial ? initial.display_name : 'Create local group'} close={close} locked={task.busy}>
      <form
        className="stack"
        onSubmit={(e) => {
          e.preventDefault()
          void task.run(async () => {
            if (
              initial &&
              !window.confirm(
                'Change ' +
                  initial.display_name +
                  '? This can affect access in ' +
                  initial.project_count +
                  ' project' +
                  (initial.project_count === 1 ? '' : 's') +
                  '.',
              )
            )
              return
            if (initial && kind === 'details')
              await mutate(
                '/admin/groups/' + initial.id,
                { version: initial.version, display_name: name, disabled },
                'PATCH',
              )
            else if (initial)
              await mutate(
                '/admin/groups/' + initial.id + '/members',
                { version: initial.version, member_ids: ids },
                'PUT',
              )
            else await mutate('/admin/groups', { display_name: name, member_ids: ids })
            done()
          })
        }}
      >
        {kind !== 'members' && (
          <label>
            Group name
            <input required value={name} onChange={(e) => set(e.target.value)} />
          </label>
        )}
        {kind === 'details' ? (
          <Toggle checked={disabled} onChange={disable}>
            Disable group
          </Toggle>
        ) : (
          <>
            <Picker usersOnly pick={(user) => select([...ids, user.id])} except={ids} label="Add a member" />
            {people.status}
            <div className="members">
              {ids.map((id) => (
                <div key={id} className="row">
                  <span className="grow">{display(id)}</span>
                  <IconButton label={'Remove ' + display(id)} onClick={() => select(ids.filter((x) => x !== id))}>
                    <X />
                  </IconButton>
                </div>
              ))}
            </div>
            {initial && (
              <div className="notice stack compact">
                <span>
                  {initial.project_count} project{initial.project_count === 1 ? '' : 's'} may be affected.
                </span>
                {added.length > 0 && <span>Adding {added.map(display).join(', ')}</span>}
                {removed.length > 0 && <span>Removing {removed.map(display).join(', ')}</span>}
              </div>
            )}
          </>
        )}
        <ErrorNotice error={task.error} />
        <div className="actions">
          <button className="primary" disabled={task.busy}>
            {initial ? 'Save changes' : 'Create group'}
          </button>
        </div>
      </form>
    </Dialog>
  )
}

function Groups() {
  const { refresh } = useApp()
  const list = useRead<{ items: Group[] }>('/admin/groups')
  const [target, edit] = useState<{ group?: Group; kind: 'local' | 'details' | 'members' }>()
  return (
    <section className="stack block">
      <div className="row wrap">
        <h2 className="grow">Groups</h2>
        <button className="primary" onClick={() => edit({ kind: 'local' })}>
          <Plus />
          New local group
        </button>
      </div>
      {list.status ??
        list.data?.items.map((group) => (
          <div className="row wrap role-row" key={group.id}>
            <div className="grow">
              <strong>{group.display_name}</strong>
              <small>
                {group.member_ids.length} member{group.member_ids.length === 1 ? '' : 's'} · {group.source}
                {group.disabled ? ' · Disabled' : ''}
              </small>
            </div>
            {group.source === 'local' ? (
              <>
                <button className="border" onClick={() => edit({ kind: 'details', group })}>
                  Edit
                </button>
                <button className="border" onClick={() => edit({ kind: 'members', group })}>
                  Members
                </button>
              </>
            ) : (
              <small>Managed in Microsoft Entra</small>
            )}
          </div>
        ))}
      {target && (
        <GroupEdit
          initial={target.group}
          kind={target.kind}
          close={() => edit(undefined)}
          done={() => {
            edit(undefined)
            list.retry()
            refresh('Group saved')
          }}
        />
      )}
    </section>
  )
}

function Projects() {
  const { projects, open, refresh } = useApp()
  const [name, set] = useState('')
  const [owner, select] = useState<Principal>()
  const task = useAction()
  return (
    <section className="stack block">
      <div className="row">
        <h2 className="grow">Shared projects</h2>
        <HelpLink article="teams" />
      </div>
      <form
        className="stack"
        onSubmit={(e) => {
          e.preventDefault()
          void task.run(async () => {
            await mutate('/projects', { name, owner_id: owner!.id })
            select(undefined)
            set('')
            refresh('Shared project created')
          })
        }}
      >
        <label>
          Project name
          <input required value={name} onChange={(e) => set(e.target.value)} />
        </label>
        <Picker usersOnly pick={select} label="Project owner" />
        {owner && <p>Owner · {owner.display_name}</p>}
        <div className="actions">
          <button className="primary" disabled={!owner || task.busy}>
            Create project
          </button>
        </div>
        <ErrorNotice error={task.error} />
      </form>
      <h3>Your shared projects</h3>
      <small>Only their owners can manage project settings and membership.</small>
      {projects
        .filter((p) => p.kind === 'shared')
        .map((p) => (
          <div className="row role-row" key={p.id}>
            <span className="grow">
              {p.name}
              <small>{p.role}</small>
            </span>
            {p.role === 'owner' && (
              <button className="border" onClick={() => open({ type: 'project', project: p })}>
                Manage
              </button>
            )}
          </div>
        ))}
    </section>
  )
}
type Suspended = {
  project_id: string
  name: string
  owner_id: string
  owners: { id: string; display_name: string; disabled: boolean }[]
  shared: boolean
  owner_version: number
  access_version: number
  tree_version: number
}
type RecoveryReceipt = {
  id: string
  expires_at: string
  impact: {
    pages: number
    folders: number
    publications: number
    memberships: number
    item_grants: number
    active_links: number
  }
}
function Recovery() {
  const list = useRead<{ items: Suspended[] }>('/admin/recoveries')
  const [target, select] = useState<Suspended>()
  const [owner, assign] = useState<Principal>()
  const [reason, set] = useState('')
  const [auth, record] = useState('')
  const [pending, receipt] = useState<RecoveryReceipt>()
  const task = useAction()
  return (
    <section className="stack block">
      <div className="row">
        <h2 className="grow">Owner recovery</h2>
        <HelpLink article="recovery" />
      </div>
      <p>
        Request recovery after signing in again. A separate operator must verify the request before access changes.
      </p>
      {list.status ??
        (!list.data?.items.length ? (
          <small>No projects awaiting recovery</small>
        ) : (
          list.data.items.map((p) => (
            <div className="row" key={p.project_id}>
              <span className="grow">
                {p.name} · {p.shared ? 'Shared' : 'Personal'}
                {p.owners.map((person) => (
                  <small key={person.id}>
                    {person.display_name} · {person.id.slice(0, 8)}
                  </small>
                ))}
              </span>
              <button
                className="border"
                onClick={() => {
                  select(p)
                  set('')
                  record('')
                  assign(undefined)
                  receipt(undefined)
                }}
              >
                Request recovery
              </button>
            </div>
          ))
        ))}
      {target && (
        <Dialog
          title={target.shared ? 'Reassign project' : 'Convert personal project'}
          close={() => select(undefined)}
        >
          {pending ? (
            <div className="stack">
              <p>Awaiting an independent operator decision.</p>
              <code>{pending.id}</code>
              <p>
                {target.name} · {target.owners.map((person) => person.display_name).join(', ')} →{' '}
                {owner?.display_name}
              </p>
              <p>Expires {new Date(pending.expires_at).toLocaleString()}</p>
              <p>
                The request covers {pending.impact.pages} pages, {pending.impact.folders} folders and{' '}
                {pending.impact.publications} activated versions.
              </p>
              <p>
                Current access includes {pending.impact.memberships} project memberships,{' '}
                {pending.impact.item_grants} individual grants and {pending.impact.active_links} active links.
              </p>
              <strong>
                {target.shared
                  ? 'The proposed owner will control this project.'
                  : 'Conversion clears grants and links and gives the proposed owner control of this shared project.'}
              </strong>
            </div>
          ) : (
            <form
              className="stack"
              onSubmit={(e) => {
                e.preventDefault()
                void task.run(async () => {
                  const { project_id, owner_id, owner_version, access_version, tree_version } = target
                  const data = await mutate<RecoveryReceipt>('/admin/recoveries', {
                    project_id,
                    owner_id,
                    owner_version,
                    access_version,
                    tree_version,
                    new_owner_id: owner!.id,
                    reason,
                    kind: target.shared ? 'reassign' : 'convert',
                    authorization: target.shared ? undefined : auth,
                  })
                  receipt(data)
                })
              }}
            >
              <p>
                {target.name} ·{' '}
                {target.owners
                  .map((person) => person.display_name + ' (' + person.id.slice(0, 8) + ')')
                  .join(', ')}{' '}
                ·{' '}
                {target.shared
                  ? 'Transfer ownership'
                  : 'Revoke grants and links, then convert to a shared project'}
              </p>
              <Picker
                label="Proposed new owner"
                usersOnly
                pick={assign}
                except={target.owners.map((person) => person.id)}
              />
              {owner && <p>{owner.display_name}</p>}
              <label>
                Reason
                <textarea required value={reason} onChange={(e) => set(e.target.value)} />
              </label>
              {!target.shared && (
                <label>
                  Organizational authorization
                  <textarea required value={auth} onChange={(e) => record(e.target.value)} />
                </label>
              )}
              <ErrorNotice error={task.error} />
              <button className="primary" disabled={!owner || task.busy}>
                Request recovery
              </button>
            </form>
          )}
        </Dialog>
      )}
    </section>
  )
}
export default function Admin() {
  const { session, go, route } = useApp()
  const sections = [
    ['site', 'Site settings', Settings],
    ['oauth', 'OAuth clients', OAuthClients],
    ...(session.multi_user
      ? ([
          ['users', 'Users', Users],
          ['groups', 'Groups', Groups],
          ['projects', 'Projects', Projects],
          ['microsoft', 'Microsoft Entra', Microsoft],
          ['recovery', 'Recovery', Recovery],
        ] as const)
      : []),
    ['audit', 'Activity', Activity],
    ['diagnostics', 'Diagnostics', Diagnostics],
  ] as const
  const Screen = sections.find(([id]) => id === route.id)?.[2] ?? Settings
  return (
    <div className="sheet narrow stack">
      <h1>Settings</h1>
      <nav className={'row wrap tabs' + (session.multi_user ? ' team-tabs' : '')} aria-label="Settings">
        {sections.map(([id, title]) => (
          <button key={id} aria-pressed={id === (route.id || 'site')} onClick={() => go('/admin/' + id)}>
            {title}
          </button>
        ))}
      </nav>
      <Screen />
    </div>
  )
}
