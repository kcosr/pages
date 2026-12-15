import { useState } from 'react'
import { Bot, UserRound, ShieldAlert } from 'lucide-react'
import { mutate, Failure } from '../app/api'
import { useApp } from '../app/model'
import { Dialog, ErrorNotice, shortDate, useAction } from '../app/ui'
import type { Change } from './Comparison'
import './editing.css'

export type VersionState = 'saved' | 'active' | 'previous'
export type Entry = {
  project_id: string | null
  parent_id: string | null
  page_id: string
  title: string
  submission_id: string
  manifest_hash: string
  author: string
  credential: string
  agent: boolean
  message: string | null
  submitted_at: string
  status: VersionState | 'working' | 'discarded'
  version_no: number | null
  base_version: number | null
  base_activation: number
  active_version: number | null
  activation_no: number
  can_edit: boolean
  can_trash: boolean
  expected_version: number
  withdrawn: boolean
}
export type Numbered = Entry & {
  version_no: number
  files: Change[]
  warnings: string[]
  audience: { shared: boolean; live_links: number; grant_count: number; grants: { name: string; role: string }[] }
  author_warning: string | null
  can_activate: boolean
  can_discard: boolean
  can_manage_policy: boolean
  can_withdraw: boolean
  live_withdrawn: boolean
}
export type Listing = Pick<
  Entry,
  | 'submission_id'
  | 'author'
  | 'agent'
  | 'credential'
  | 'submitted_at'
  | 'message'
  | 'withdrawn'
  | 'manifest_hash'
  | 'activation_no'
  | 'active_version'
> & {
  version_no: number
  status: VersionState
}
export const detail = (id: string) => '/submissions/' + id + '/version'
export const versionPath = (id: string) => '/versions/' + id

export function Badge({ state, withdrawn }: { state: Entry['status']; withdrawn?: boolean }) {
  return (
    <span
      className={
        'tag' + (withdrawn ? ' danger' : state === 'active' ? ' good' : state === 'saved' ? ' inactive' : '')
      }
    >
      {withdrawn
        ? 'Withdrawn'
        : {
            active: 'Active',
            previous: 'Previously active',
            saved: 'Inactive',
            working: 'Working draft',
            discarded: 'Discarded',
          }[state]}
    </span>
  )
}

export function Identity({
  author,
  credential,
  agent,
  date,
}: {
  author: string
  credential: string
  agent: boolean
  date: string
}) {
  return (
    <small className="byline">
      {agent ? <Bot /> : <UserRound />}
      <span>
        <strong>{author}</strong> · {agent ? 'Agent · ' + credential : 'Person'} · {shortDate(date)}
      </span>
    </small>
  )
}

export function Audience({ version }: { version: Numbered }) {
  const info = version.audience
  return (
    info && (
      <section className="version-audience stack compact">
        <h3>Who will see this version</h3>
        <p>
          {info.shared ? 'Shared audience' : 'Private audience'} · {info.live_links} live link
          {info.live_links === 1 ? '' : 's'} · {info.grant_count} grant{info.grant_count === 1 ? '' : 's'}
        </p>
        {info.grants.map((grant, index) => (
          <small key={index}>
            {grant.name} · {grant.role}
          </small>
        ))}
        {info.live_links > 0 && (
          <small>Every live link follows the active version. Snapshots stay on their original version.</small>
        )}
      </section>
    )
  )
}

export function RenameCollision({
  entry,
  done,
}: {
  entry: Entry
  done: (title: string, version: number) => void
}) {
  const [title, setTitle] = useState(entry.title)
  const task = useAction()
  const disabled = task.busy || !title.trim() || title.trim() === entry.title
  function rename() {
    if (disabled) return
    void task.run(async () => {
      const renamed = await mutate<{ title: string; version: number }>(
        '/items/' + entry.page_id,
        { title: title.trim(), expected_version: entry.expected_version },
        'PATCH',
      )
      done(renamed.title, renamed.version)
    })
  }
  return (
    <div className="stack compact">
      <label>
        New page title
        <input
          autoFocus
          value={title}
          maxLength={180}
          onChange={(e) => setTitle(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter') {
              e.preventDefault()
              rename()
            }
          }}
        />
      </label>
      <button type="button" className="border" onClick={rename} disabled={disabled}>
        Rename page
      </button>
      <ErrorNotice error={task.error} />
    </div>
  )
}

export function ActivateDialog({
  version,
  checking = false,
  close,
  reload,
}: {
  version: Numbered
  checking?: boolean
  close: () => void
  reload: () => void
}) {
  const { showActive } = useApp()
  const task = useAction()
  const number = version.version_no
  return (
    <Dialog title={'Activate v' + number + '?'} close={close} locked={task.busy}>
      <div className="stack">
        <div className="stack compact">
          <strong>{version.title}</strong>
          <Identity
            author={version.author}
            credential={version.credential}
            agent={version.agent}
            date={version.submitted_at}
          />
          {version.message && <p>{version.message}</p>}
        </div>
        <p>
          {version.active_version
            ? 'Readers will see v' + number + ' in place of v' + version.active_version + '.'
            : 'This makes the page visible in its folder for the first time.'}{' '}
          All saved versions keep their numbers.
        </p>
        {version.status === 'saved' && version.base_activation !== version.activation_no && (
          <p className="notice error">
            <ShieldAlert />
            The active version has changed since this version was prepared. Activating replaces the entire page.
          </p>
        )}
        <Audience version={version} />
        {version.author_warning && <p className="notice error">{version.author_warning}</p>}
        <ErrorNotice
          error={task.error}
          retry={task.error instanceof Failure && task.error.status === 409 ? reload : undefined}
        />
        {task.error instanceof Failure && task.error.code === 'title_unavailable' && (
          <RenameCollision entry={version} done={reload} />
        )}
        <div className="actions">
          <button disabled={task.busy} onClick={close}>
            Cancel
          </button>
          <button
            className="primary"
            aria-disabled={checking || undefined}
            disabled={
              task.busy ||
              !version.can_activate ||
              version.withdrawn ||
              version.status === 'active' ||
              (task.error instanceof Failure && task.error.status === 409)
            }
            onClick={() =>
              !checking &&
              task.run(async () => {
                await mutate('/pages/' + version.page_id + '/activations', {
                  version_no: number,
                  expected_activation: version.activation_no,
                })
                showActive(version.page_id, number)
              })
            }
          >
            Activate v{number}
          </button>
        </div>
      </div>
    </Dialog>
  )
}
