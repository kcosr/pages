import { useEffect, useRef, useState } from 'react'
import { Link2, Search, UserRound, UsersRound, X } from 'lucide-react'
import { Activity } from './Activity'
import { Failure, mutate, post, query } from '../app/api'
import { type Item, type Project, type Role, useApp } from '../app/model'
import {
  CopyValue,
  Dialog,
  ErrorNotice,
  HelpLink,
  IconButton,
  shortDate,
  useAction,
  useDebounce,
  useList,
  useRead,
} from '../app/ui'

export function AccessDetails({ item, userId }: { item: Item; userId?: string }) {
  const access = useRead<{
    role: string
    sources: { kind: string; display_name: string; role: Role; via: string }[]
  }>(query('/items/' + item.id + '/access', { user_id: userId }))
  return (
    access.status ?? (
      <div className="stack compact">
        <strong>Effective role · {access.data?.role}</strong>
        {access.data?.sources.map((source, i) => (
          <div key={i} className="row">
            <span className="grow">
              {source.display_name}
              <small>
                {source.kind} · {source.via}
              </small>
            </span>
            <span className="tag">{source.role}</span>
          </div>
        ))}
        <small>Removing one grant leaves any other sources of access in place.</small>
      </div>
    )
  )
}

export type Principal = { id: string; display_name: string; kind: 'user' | 'group' }
type Grant = {
  principal_id: string
  display_name: string
  kind: Principal['kind']
  role: Role
  disabled: boolean
}
type Inherited = Omit<Grant, 'role'> & {
  role: Role
  via: 'owner' | 'project' | 'folder'
  source_name: string
  source_id: string
}
type Grants = {
  agent_activation_allowed: boolean
  access_version: number
  grants: Grant[]
  inherited: Inherited[]
}

export function Picker({
  pick,
  itemId,
  projectId,
  usersOnly,
  except = [],
  label = 'Add a person or group',
}: {
  pick: (principal: Principal) => void
  itemId?: string
  projectId?: string
  usersOnly?: boolean
  except?: string[]
  label?: string
}) {
  const [input, set] = useState('')
  const q = useDebounce(input.trim())
  const ready = Array.from(q).length >= 2
  const list = useRead<{ items: Principal[] }>(
    ready ? query('/principals', { q, item_id: itemId, project_id: projectId }) : null,
  )
  const items = list.data?.items.filter((p) => (!usersOnly || p.kind === 'user') && !except.includes(p.id))
  return (
    <div className="stack compact">
      <label>
        {label}
        <span className="filter">
          <Search />
          <input type="search" value={input} placeholder="Search by name" onChange={(e) => set(e.target.value)} />
        </span>
      </label>
      {input.trim() && Array.from(input.trim()).length < 2 && (
        <small>Enter at least 2 characters of a display name.</small>
      )}
      {ready &&
        q === input.trim() &&
        (list.status ?? (
          <div className="options stack results">
            {items?.length ? (
              items.map((p) => (
                <button
                  type="button"
                  key={p.id}
                  onClick={() => {
                    pick(p)
                    set('')
                  }}
                >
                  {p.kind === 'user' ? <UserRound /> : <UsersRound />}
                  <span>
                    {p.display_name}
                    <small>
                      {p.kind} · {p.id}
                    </small>
                  </span>
                </button>
              ))
            ) : (
              <small>No matching people or groups</small>
            )}
          </div>
        ))}
    </div>
  )
}

type Owner = { id: string; display_name: string; disabled: boolean }
type OwnerPreview = {
  project_id: string
  name: string
  owners_before: Owner[]
  owners_after: Owner[]
  remaining_role: Role | null
  pages: number
  folders: number
  project_members: number
  item_grants: number
  active_links: number
  access_version: number
  tree_version: number
  confirmation: string
}
type AccessChange = { access_version: number; grants: Pick<Grant, 'principal_id' | 'role'>[] }

function Owners({ people, when }: { people: Owner[]; when: 'before' | 'after' }) {
  const { session } = useApp()
  return (
    <section className={'stack compact owners-' + when}>
      <strong>Owners {when}</strong>
      {people.map((person) => (
        <div key={person.id}>
          <span>
            {person.display_name}
            {person.id === session.user_id && ' (you)'}
          </span>
          {person.disabled && <span className="tag">Disabled</span>}
          <small className="owner-identifier">{person.id}</small>
        </div>
      ))}
    </section>
  )
}

function Roles({
  path,
  initial,
  item,
  project,
  reload,
}: {
  path: string
  initial: Grants
  item?: Item
  project?: Project
  reload: () => void
}) {
  const { refresh, open, go } = useApp()
  const [entries, set] = useState(initial.grants)
  const [inspect, show] = useState<Principal>()
  const [review, confirm] = useState<{ preview: OwnerPreview; change: AccessChange }>()
  const heading = useRef<HTMLHeadingElement>(null)
  useEffect(() => {
    if (review) heading.current?.focus()
  }, [review])
  const action = useAction()
  const changed = JSON.stringify(entries) !== JSON.stringify(initial.grants)
  const originals = new Set(initial.grants.filter((g) => g.role === 'owner').map((g) => g.principal_id))
  const owners = entries.filter((g) => g.role === 'owner')
  const ownerChange =
    !!project && (owners.length !== originals.size || owners.some((g) => !originals.has(g.principal_id)))
  const lastOwner = !!project && !owners.some((g) => !g.disabled)
  const stale = !!project && action.error instanceof Failure && action.error.status === 409
  function save() {
    return action.run(async () => {
      if (stale || lastOwner) return
      const change = review?.change ?? {
        access_version: initial.access_version,
        grants: entries.map(({ principal_id, role }) => ({ principal_id, role })),
      }
      if (ownerChange && !review) {
        const preview = await post<OwnerPreview>(path + '-preview', change)
        confirm({ preview, change })
        return
      }
      await mutate(path, { ...change, confirmation: review?.preview.confirmation }, 'PUT')
      open(null)
      if (review && review.preview.remaining_role !== 'owner') go('/')
      refresh('Access updated')
    })
  }
  if (review) {
    const { preview } = review
    const losesControl = preview.remaining_role !== 'owner'
    return (
      <div className="stack owner-preview">
        <h3 ref={heading} tabIndex={-1}>
          Change project owners?
        </h3>
        <p>
          Owners can manage membership, sharing and Trash throughout <strong>{preview.name}</strong>. All
          membership changes will be saved together.
        </p>
        <div className="columns">
          <Owners when="before" people={preview.owners_before} />
          <Owners when="after" people={preview.owners_after} />
        </div>
        <div className="owner-impact stack compact">
          <span>
            Pages · {preview.pages} &nbsp; Folders · {preview.folders}
          </span>
          <span>
            Project members · {preview.project_members} &nbsp; Direct grants · {preview.item_grants} &nbsp; Active
            links · {preview.active_links}
          </span>
        </div>
        <strong className="owner-role">
          Your project role after saving ·{' '}
          {preview.remaining_role
            ? { owner: 'Owner', editor: 'Editor', viewer: 'Viewer' }[preview.remaining_role]
            : 'No project access'}
        </strong>
        {losesControl && (
          <p className="notice error">
            You will lose owner access. Only another owner can give it back to you.
            {preview.remaining_role === null &&
              ' Individual grants and links may still give you access to specific items.'}
          </p>
        )}
        <small>Owner changes require a sign-in within the last five minutes.</small>
        <ErrorNotice error={action.error} />
        {stale && <small>Reload the current members and choose your changes again.</small>}
        <div className="actions">
          {stale ? (
            <button onClick={reload}>Reload members</button>
          ) : (
            <button
              disabled={action.busy}
              onClick={() => {
                action.clear()
                confirm(undefined)
              }}
            >
              Back
            </button>
          )}
          <button
            className={'primary' + (losesControl ? ' danger' : '')}
            disabled={action.busy || stale}
            onClick={save}
          >
            Save owner changes
          </button>
        </div>
      </div>
    )
  }
  return (
    <div className="stack">
      <fieldset className="stack" disabled={action.busy || stale}>
        <small>
          {item
            ? 'Direct access adds to inherited permissions. Sharing a folder also shares descendants.'
            : 'Project roles apply to all folders and pages. Members may have additional direct access.'}
        </small>
        <Picker
          itemId={item?.id}
          projectId={project?.id}
          pick={(p) =>
            set([
              ...entries,
              { principal_id: p.id, display_name: p.display_name, kind: p.kind, role: 'viewer', disabled: false },
            ])
          }
          except={entries.map((g) => g.principal_id)}
        />
        <div>
          {entries.length ? (
            entries.map((g) => (
              <div className="row role-row" key={g.principal_id}>
                {g.kind === 'user' ? <UserRound /> : <UsersRound />}
                <span className="grow">
                  {g.display_name}
                  {g.disabled && <span className="tag">Disabled</span>}
                  <small>{g.kind}</small>
                </span>
                <select
                  disabled={g.disabled}
                  aria-label={'Role for ' + g.display_name}
                  value={g.role}
                  onChange={(e) =>
                    set(
                      entries.map((prev) => (prev === g ? { ...g, role: e.target.value as Grant['role'] } : prev)),
                    )
                  }
                >
                  <option value="viewer">Viewer</option>
                  <option value="editor">Editor</option>
                  {project && g.kind === 'user' && <option value="owner">Owner</option>}
                </select>
                <IconButton
                  label={'Remove ' + g.display_name}
                  onClick={() => set(entries.filter((prev) => prev !== g))}
                >
                  <X />
                </IconButton>
              </div>
            ))
          ) : (
            <small>No direct grants</small>
          )}
        </div>
        <small>
          Viewers can read active pages. Editors can also organize pages, edit source and activate versions.
          {project && ' Owners manage access and Trash. Only individual users can be owners.'}
        </small>
        {initial.agent_activation_allowed && (
          <p className="notice">
            Agent activation is allowed here. Readers will also see versions activated by authorized agents.
          </p>
        )}
        {lastOwner && (
          <p role="alert" className="notice error">
            Keep at least one active owner. Choose another owner before removing the last one.
          </p>
        )}
        {entries.some((g) => g.disabled) && (
          <small>
            Disabled entries have no effect. Keep them unchanged or remove them to prevent future access.
          </small>
        )}
        {item && (
          <section className="stack compact">
            <h3>Inherited access</h3>
            {initial.inherited.map((entry) => (
              <div className="row" key={entry.via + entry.source_id + entry.principal_id}>
                {entry.kind === 'group' ? <UsersRound /> : <UserRound />}
                <span className="grow">
                  {entry.display_name}
                  <small>
                    {entry.via === 'folder' ? 'Folder' : 'Project'} · {entry.source_name}
                  </small>
                </span>
                {entry.disabled && <span className="tag">Disabled</span>}
                <span className="tag">{entry.role}</span>
              </div>
            ))}
            <small>Change an inherited role at its source. The highest active role applies.</small>
          </section>
        )}
        {item && (
          <details>
            <summary>Why can they see this?</summary>
            <Picker itemId={item.id} label="Check a person's current access" pick={show} usersOnly />
            {inspect && (
              <div className="block stack compact">
                <b>{inspect.display_name}</b>
                <AccessDetails item={item} userId={inspect.id} />
              </div>
            )}
          </details>
        )}
      </fieldset>
      <ErrorNotice error={action.error} />
      {stale && <small>Reload the current members and choose your changes again.</small>}
      <div className="actions">
        <HelpLink article={item ? 'sharing' : 'teams'} />
        {stale && <button onClick={reload}>Reload members</button>}
        <button
          type="button"
          className="primary"
          disabled={!changed || action.busy || lastOwner || stale}
          onClick={save}
        >
          Save access
        </button>
      </div>
    </div>
  )
}

type Link = {
  id: string
  restricted: boolean
  snapshot_no: number | null
  expires_at: string | null
  revoked_at: string | null
  created_at: string
  recipients: { principal_id: string; display_name: string }[]
}
type Links = { items: Link[]; access_version: number }
function daysFromNow(n: number) {
  const d = new Date(Date.now() + n * 86400000)
  return new Date(d.getTime() - d.getTimezoneOffset() * 60000).toISOString().slice(0, 16)
}

type LinkChoices = {
  access_version: number
  restricted: boolean
  snapshot_no: number | null
  expires_at: string | null
  recipient_ids: string[]
}
type LinkReview = {
  agent_activation_allowed: boolean
  confirmation: string
  title: string
  version_no: number
  person_count: number
  recipients: (Principal & { member_count: number; members?: { id: string; display_name: string }[] })[]
}
function ShareLinks({ item }: { item: Item }) {
  const { session, refresh } = useApp()
  const [restricted, limit] = useState(session.multi_user)
  const [snapshot, setSnapshot] = useState(true)
  const [snapshotVersion, setSnapshotVersion] = useState(item.active_version ?? 1)
  const [expires, setExpiry] = useState(() => daysFromNow(30))
  const [never, setNever] = useState(false)
  const [preview, review] = useState<{ choices: LinkChoices; result: LinkReview }>()
  const [recipients, set] = useState<Principal[]>([])
  const [secret, show] = useState('')
  const path = '/pages/' + item.id + '/links'
  const links = useRead<Links>(path)
  const history = useList<{ version_no: number; withdrawn: boolean; status: string }>(
    snapshot ? '/pages/' + item.id + '/versions' : null,
  )
  const action = useAction()
  const access_version = links.data?.access_version
  if (secret)
    return (
      <div className="stack">
        <p>
          <strong>Link created</strong>
        </p>
        <p>Copy this view-only link now. For privacy it will not be shown again.</p>
        <CopyValue label="Sharing link" value={secret} />
        <button className="primary" onClick={() => show('')}>
          Done
        </button>
      </div>
    )
  if (preview) {
    const { choices, result } = preview
    return (
      <div className="stack">
        <h3>Review link</h3>
        <strong>{result.title}</strong>
        {choices.restricted ? (
          <section className="stack compact">
            <strong>Only selected recipients · {result.person_count} eligible now</strong>
            {result.recipients.map((p) => (
              <div key={p.id}>
                <div className="row">
                  {p.kind === 'group' ? <UsersRound /> : <UserRound />}
                  <span>
                    {p.display_name} · {p.kind === 'group' ? p.member_count + ' eligible' : p.kind}
                  </span>
                </div>
                {p.members && (
                  <small>{p.members.map((m) => m.display_name).join(', ') || 'No current members'}</small>
                )}
              </div>
            ))}
            <small>
              Recipients must sign in. Group membership is checked each time. New members may gain access.
            </small>
          </section>
        ) : (
          <p className="notice error">Anyone with the link can open and forward it without signing in.</p>
        )}
        {choices.snapshot_no === null ? (
          <p className="notice">
            Live · v{result.version_no} now. This link follows the active version, even when an older version is
            activated.
            {result.agent_activation_allowed && ' Authorized agents can also change what link recipients see.'}
          </p>
        ) : (
          <p>Snapshot · v{result.version_no}. This link always opens this version.</p>
        )}
        <strong>
          {choices.expires_at
            ? 'Expires ' + new Date(choices.expires_at).toLocaleString()
            : 'No expiry · revoke the link to end access'}
        </strong>
        <small>Viewers can save copies of the files. The link adds no library entry.</small>
        <ErrorNotice error={action.error} />
        <div className="actions">
          <button
            className="border"
            disabled={action.busy}
            onClick={() => {
              action.clear()
              review(undefined)
            }}
          >
            Edit choices
          </button>
          <button
            className="primary"
            disabled={action.busy}
            onClick={() =>
              action.run(async () => {
                const created = await mutate<{ url?: string }>(path, {
                  ...choices,
                  confirmation: result.confirmation,
                })
                links.retry()
                refresh()
                review(undefined)
                if (!created.url)
                  throw new Error(
                    'The link was created but its secret is unavailable. Revoke it and create another.',
                  )
                show(created.url)
              })
            }
          >
            Create link
          </button>
        </div>
      </div>
    )
  }
  return (
    <div className="stack">
      <form
        className="stack"
        onSubmit={(e) => {
          e.preventDefault()
          void action.run(async () => {
            if (access_version === undefined) return
            const choices = {
              access_version,
              restricted,
              snapshot_no: snapshot ? snapshotVersion : null,
              expires_at: never ? null : new Date(expires).toISOString(),
              recipient_ids: restricted ? recipients.map((p) => p.id) : [],
            }
            const result = await post<LinkReview>('/pages/' + item.id + '/link-preview', choices)
            review({ result, choices })
          })
        }}
      >
        <label>
          Who can use the link
          <select
            value={restricted ? 'named' : 'public'}
            onChange={(e) => {
              const named = e.target.value === 'named'
              limit(named)
              setSnapshot(true)
              setExpiry(daysFromNow(30))
              setNever(false)
            }}
          >
            {session.multi_user && <option value="named">Restricted link</option>}
            {session.public_links && <option value="public">Anyone with the link</option>}
          </select>
        </label>
        {restricted ? (
          <>
            <Picker itemId={item.id} pick={(p) => set([...recipients, p])} except={recipients.map((p) => p.id)} />
            {recipients.map((p) => (
              <div className="row" key={p.id}>
                <span className="grow">
                  {p.display_name} · {p.kind}
                </span>
                <IconButton
                  label={'Remove ' + p.display_name}
                  onClick={() => set(recipients.filter((r) => r !== p))}
                >
                  <X />
                </IconButton>
              </div>
            ))}
          </>
        ) : (
          <p className="notice error">Anyone with a copy can open it without signing in.</p>
        )}
        <p className="sub">Links are view-only. They never add a library listing.</p>
        <div className="row wrap">
          <label className="grow">
            Content
            <select
              value={snapshot ? 'snapshot' : 'live'}
              onChange={(e) => setSnapshot(e.target.value === 'snapshot')}
            >
              <option value="live">Live · active version</option>
              <option value="snapshot">Snapshot · fixed version</option>
            </select>
          </label>
          {snapshot && (
            <label>
              Version
              <select value={snapshotVersion} onChange={(e) => setSnapshotVersion(Number(e.target.value))}>
                {history.items
                  .filter((r) => !r.withdrawn && r.status !== 'saved')
                  .map((r) => (
                    <option key={r.version_no} value={r.version_no}>
                      v{r.version_no}
                    </option>
                  ))}
              </select>
            </label>
          )}
          {history.more}
        </div>
        {snapshot && history.status}
        {!snapshot && <small>Live links follow the active version.</small>}
        <label>
          Expiry (local time)
          <input
            required
            disabled={never}
            value={never ? '' : expires}
            type="datetime-local"
            onChange={(e) => setExpiry(e.target.value)}
          />
        </label>
        <label>
          <input type="checkbox" checked={never} onChange={(e) => setNever(e.target.checked)} />
          No expiry
        </label>
        <div className="actions">
          <HelpLink article="sharing" />
          <button
            className="primary"
            disabled={
              action.busy ||
              !links.data ||
              (restricted && !recipients.length) ||
              (snapshot &&
                !history.items.some(
                  (r) => r.version_no === snapshotVersion && !r.withdrawn && r.status !== 'saved',
                ))
            }
          >
            <Link2 />
            Review link
          </button>
        </div>
      </form>
      <ErrorNotice error={action.error} />
      <h3>Existing links</h3>
      {links.status ??
        (links.data?.items.length ? (
          links.data.items.map((link) => (
            <div className="row" key={link.id}>
              <div className="grow">
                {link.restricted ? 'Restricted' : 'Anyone'} ·{' '}
                {link.snapshot_no ? 'Snapshot v' + link.snapshot_no : 'Live'}
                {link.restricted && <small>{link.recipients.map((r) => r.display_name).join(', ')}</small>}
                <small>Created {shortDate(link.created_at)}</small>
                <small>
                  {link.revoked_at
                    ? 'Revoked'
                    : link.expires_at
                      ? 'Expires ' + shortDate(link.expires_at)
                      : 'No expiry'}
                </small>
              </div>
              {!link.revoked_at && (
                <button
                  className="danger"
                  disabled={action.busy}
                  onClick={() =>
                    action.run(async () => {
                      if (!window.confirm('Revoke this link for every recipient?')) return
                      await mutate('/links/' + link.id + '/revoke', { access_version })
                      links.retry()
                      refresh('Link revoked')
                    })
                  }
                >
                  Revoke
                </button>
              )}
            </div>
          ))
        ) : (
          <small>No links yet</small>
        ))}
    </div>
  )
}

function ProjectSettings({ project }: { project: Project }) {
  const { open, refresh } = useApp()
  const [name, setName] = useState(project.name)
  const action = useAction()
  const url = '/projects/' + project.id
  return (
    <div className="stack">
      <label>
        Project name
        <input required value={name} onChange={(e) => setName(e.target.value)} />
      </label>
      <button
        className="border"
        disabled={!name.trim() || name === project.name || action.busy}
        onClick={() =>
          action.run(async () => {
            await mutate(url, { access_version: project.access_version, name }, 'PATCH')
            open(null)
            refresh('Project renamed')
          })
        }
      >
        Rename project
      </button>
      <ErrorNotice error={action.error} />
    </div>
  )
}

export function Sharing({ item, project }: { item?: Item; project?: Project }) {
  const { open, session } = useApp()
  const [tab, setTab] = useState(session.multi_user ? 'access' : 'links')
  const path = item ? '/items/' + item.id + '/grants' : '/projects/' + project!.id + '/members'
  const [activity, setActivity] = useState(false)
  const roles = useRead<Grants>(tab === 'access' ? path : null)
  return (
    <Dialog title={project ? 'Manage ' + project.name : 'Share ' + item!.title} close={() => open(null)}>
      <div className="stack">
        {session.multi_user && (
          <div className="row tabs">
            <button aria-pressed={tab === 'access'} onClick={() => setTab('access')}>
              {project ? 'Members' : 'Library access'}
            </button>
            {item?.kind === 'page' && (
              <button aria-pressed={tab === 'links'} onClick={() => setTab('links')}>
                Links
              </button>
            )}
            {project && (
              <button aria-pressed={tab === 'project'} onClick={() => setTab('project')}>
                Project settings
              </button>
            )}
          </div>
        )}
        {tab === 'links' && item ? (
          <ShareLinks item={item} />
        ) : tab === 'project' && project ? (
          <ProjectSettings project={project} />
        ) : (
          (roles.status ??
          (roles.data && (
            <Roles path={path} initial={roles.data} item={item} project={project} reload={roles.retry} />
          )))
        )}
        {project?.role === 'owner' && tab === 'access' && (
          <details onToggle={(e) => setActivity(e.currentTarget.open)}>
            <summary>Project activity</summary>
            {activity && <Activity projectId={project.id} />}
          </details>
        )}
      </div>
    </Dialog>
  )
}
