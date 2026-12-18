import { useLayoutEffect, useState } from 'react'
import { ArrowLeft, Bot, ChevronRight, Eye, FilePenLine, History, Layers, ShieldAlert, Trash2 } from 'lucide-react'
import { mutate, query } from '../app/api'
import { useApp } from '../app/model'
import { Dialog, ErrorNotice, HelpLink, useAction, useList, useRead } from '../app/ui'
import { Frame } from '../viewer/Frame'
import { Empty } from '../library/Library'
import { Changes } from './Comparison'
import {
  ActivateDialog,
  Audience,
  Badge,
  Identity,
  detail,
  versionPath,
  type Entry,
  type Numbered,
} from './Version'

const tabs = [
  [
    'saved',
    'Inactive versions',
    'No inactive versions',
    'Versions that have never been active appear here. Activate one to make it visible to readers.',
  ],
  [
    'working',
    'My drafts',
    'No private drafts',
    'Only you can see these drafts. Resume editing where you left off.',
  ],
  [
    'discarded',
    'Discarded',
    'Nothing to clean up',
    'Owners can move pages with only discarded versions to Trash.',
  ],
] as const

function UnavailableDraft({ draft }: { draft: Entry }) {
  const { refresh } = useApp()
  const [confirm, setConfirm] = useState(false)
  const action = useAction()
  const close = () => {
    setConfirm(false)
    action.clear()
  }
  return (
    <div className="draft-row row wrap">
      <ShieldAlert />
      <div className="grow">
        <strong>{draft.title}</strong>
        {draft.withdrawn && <Badge state={draft.status} withdrawn />}
        <small>{draft.withdrawn ? 'The page owner withdrew these files.' : 'These files are unavailable.'}</small>
      </div>
      {draft.can_discard && (
        <button className="border danger" onClick={() => setConfirm(true)}>
          Discard draft
        </button>
      )}
      {confirm && (
        <Dialog title="Discard this draft?" close={close} locked={action.busy}>
          <div className="stack">
            <p>This closes your private draft of {draft.title}. Other versions stay unchanged.</p>
            <ErrorNotice error={action.error} />
            <div className="actions">
              <button onClick={close} disabled={action.busy}>
                Cancel
              </button>
              <button
                className="primary danger"
                disabled={action.busy}
                onClick={() =>
                  action.run(async () => {
                    await mutate('/editor/drafts/' + draft.submission_id + '/discard')
                    close()
                    refresh('Draft discarded')
                  })
                }
              >
                Discard draft
              </button>
            </div>
          </div>
        </Dialog>
      )}
    </div>
  )
}

export function Drafts() {
  const { go, change, projects, session } = useApp()
  const [tab, setTab] = useState(tabs[0] as (typeof tabs)[number])
  const [project, setProject] = useState('')
  const list = useList<Entry>(query('/drafts', { status: tab[0], project_id: project }), change)
  return (
    <div className="sheet stack">
      <div className="row wrap">
        <h1 className="grow">Drafts</h1>
        {session.multi_user && (
          <select aria-label="Filter by project" value={project} onChange={(e) => setProject(e.target.value)}>
            <option value="">All projects</option>
            {projects.map((p) => (
              <option key={p.id} value={p.id}>
                {p.name}
              </option>
            ))}
          </select>
        )}
        <HelpLink article="versions" />
      </div>
      <div className="row wrap tabs draft-tabs">
        {tabs.map((option) => (
          <button key={option[0]} aria-pressed={option === tab} onClick={() => setTab(option)}>
            {option[1]}
          </button>
        ))}
      </div>
      <small>{tab[3]}</small>
      {list.status ??
        (list.items.length ? (
          <div className="entries">
            {list.items.map((row) =>
              row.status === 'working' && (row.withdrawn || !row.can_edit) ? (
                <UnavailableDraft key={row.submission_id} draft={row} />
              ) : (
                <button
                  className="draft-row"
                  key={row.submission_id}
                  data-selected={row.submission_id}
                  onClick={() =>
                    go(
                      row.status === 'working'
                        ? query('/p/' + row.page_id + '/edit', { draft: row.submission_id })
                        : versionPath(row.submission_id),
                    )
                  }
                >
                  {row.status === 'working' ? <FilePenLine /> : <Layers />}
                  <span className="grow">
                    <strong>{row.title}</strong>
                    {row.version_no != null && <span className="tag">v{row.version_no}</span>}
                    {row.withdrawn && <Badge state={row.status} withdrawn />}
                    <Identity
                      author={row.author}
                      credential={row.credential}
                      agent={row.agent}
                      date={row.submitted_at}
                    />
                    {row.message && <small>{row.message}</small>}
                  </span>
                  <span className="sub touch-hide">
                    {row.status === 'working'
                      ? 'Continue draft'
                      : row.active_version
                        ? 'Active v' + row.active_version
                        : 'New page'}
                  </span>
                  <ChevronRight />
                </button>
              ),
            )}
          </div>
        ) : (
          <Empty title={tab[2]} />
        ))}
      {list.more}
    </div>
  )
}

export function VersionScreen() {
  const { route, change } = useApp()
  const source = useRead<Numbered>(detail(route.id), change)
  const version = source.data
  if (!version) return source.status

  // Keep the current preview, file readers and focus on an unchanged refresh.
  // A changed activation or access decision must invalidate pending actions
  // instead of silently changing the counter a person is about to confirm.
  const snapshot = JSON.stringify([
    version.submission_id,
    version.status,
    version.withdrawn,
    version.live_withdrawn,
    version.activation_no,
    version.expected_version,
    version.can_edit,
    version.can_activate,
    version.can_discard,
    version.can_manage_policy,
    version.can_withdraw,
    version.can_trash,
    version.audience,
  ])
  return <VersionDetails key={snapshot} version={version} checking={source.refreshing} retry={source.retry} />
}

function VersionDetails({
  version,
  checking,
  retry,
}: {
  version: Numbered
  checking: boolean
  retry: () => void
}) {
  const { go, open, refresh } = useApp()
  const [modal, set] = useState<'preview' | 'activate' | 'discard'>()
  const task = useAction()
  // History, policy and Trash dialogs live above this component in the shell.
  useLayoutEffect(() => () => open(null), [open])
  const discarded = version.status === 'discarded'
  const unavailable = discarded || version.withdrawn
  const current = version.status === 'active'
  const active = version.active_version && !version.live_withdrawn
  function close() {
    task.clear()
    set(undefined)
  }
  return (
    <div className="sheet stack version-detail">
      <div className="row">
        <button onClick={() => go('/drafts')}>
          <ArrowLeft />
          Drafts
        </button>
        <span className="grow" />
        <HelpLink article="versions" />
      </div>
      <div className="row wrap version-heading">
        <h1 className="grow">{version.title}</h1>
        <strong>v{version.version_no}</strong>
        <Badge state={version.status} withdrawn={version.withdrawn} />
      </div>
      <div className="stack compact">
        <Identity
          author={version.author}
          credential={version.credential}
          agent={version.agent}
          date={version.submitted_at}
        />
        <small>
          {version.base_version ? 'Based on v' + version.base_version : 'New page'} ·{' '}
          {active
            ? 'Active v' + version.active_version
            : version.live_withdrawn
              ? 'Active version withdrawn'
              : 'No active version'}
        </small>
        {version.message && <p>{version.message}</p>}
      </div>
      {version.author_warning && (
        <p className="notice error">
          <ShieldAlert />
          {version.author_warning}
        </p>
      )}
      {version.warnings?.map((warning, i) => (
        <p key={i} className="notice">
          {warning}
        </p>
      ))}
      {unavailable && (
        <p className="notice">Files are unavailable for this {discarded ? 'discarded' : 'withdrawn'} version.</p>
      )}
      <div className="row wrap version-actions">
        {!unavailable && (
          <button className="border" onClick={() => set('preview')}>
            <Eye />
            Preview
          </button>
        )}
        {!unavailable && version.can_edit && (
          <button
            className="border"
            onClick={() => go(query('/p/' + version.page_id + '/edit', { version: version.submission_id }))}
          >
            <FilePenLine />
            Edit a copy
          </button>
        )}
        {(!discarded || version.active_version !== null) && (
          <button
            onClick={() =>
              open({
                type: 'history',
                item: {
                  id: version.page_id,
                  title: version.title,
                  active_version: version.active_version,
                  live_withdrawn: version.live_withdrawn,
                  allowed_actions: [
                    ...(version.can_withdraw ? ['withdraw'] : []),
                    ...(version.can_edit ? ['activate'] : []),
                  ],
                },
              })
            }
          >
            <History />
            Version history
          </button>
        )}
        {!!active && <button onClick={() => go('/p/' + version.page_id)}>Open current</button>}
        {!unavailable && version.can_activate && !current && (
          <button className="primary" aria-disabled={checking} onClick={() => !checking && set('activate')}>
            Activate
          </button>
        )}
      </div>
      {!unavailable && !current && <Audience version={version} />}
      {!unavailable && version.files && (
        <section className="stack compact">
          <h2>{active && !current ? 'Compare with active v' + version.active_version : 'Source files'}</h2>
          <small>Check the source before running a preview. Large text files show a partial comparison.</small>
          {version.files.map((file) => (
            <Changes
              key={file.path}
              file={file}
              beforeLabel="active file"
              afterLabel="version file"
              before={
                file.old_size != null && file.old_sha256 && active
                  ? {
                      url: query('/pages/' + version.page_id + '/files', { version_no: version.active_version }),
                      file: { path: file.path, size: file.old_size, sha256: file.old_sha256 },
                    }
                  : undefined
              }
              after={
                file.change === 'removed'
                  ? undefined
                  : { url: '/submissions/' + version.submission_id + '/files', file }
              }
            />
          ))}
          <small className="mono">SHA-256 · {version.manifest_hash}</small>
        </section>
      )}
      <div className="row wrap block">
        {version.can_manage_policy && (
          <button
            onClick={() =>
              open({ type: 'policy', target: { kind: 'page', id: version.page_id, title: version.title } })
            }
          >
            <Bot />
            Agent activation
          </button>
        )}
        {version.can_discard && version.status === 'saved' && (
          <button className="danger" onClick={() => set('discard')}>
            Discard version
          </button>
        )}
        {version.can_trash && !version.active_version && (
          <button
            className="danger"
            onClick={() =>
              open({
                type: 'trash',
                item: {
                  id: version.page_id,
                  title: version.title,
                  project_id: version.project_id,
                  version: version.expected_version,
                },
              })
            }
          >
            <Trash2 />
            Move to Trash
          </button>
        )}
      </div>
      {modal === 'preview' && (
        <Dialog title="Preview" large close={close}>
          <Frame
            target={
              version.status === 'saved'
                ? { submission_id: version.submission_id }
                : { page_id: version.page_id, version_no: version.version_no }
            }
          />
        </Dialog>
      )}
      {modal === 'activate' && (
        <ActivateDialog
          version={version}
          checking={checking}
          close={close}
          reload={() => {
            close()
            retry()
          }}
        />
      )}
      {modal === 'discard' && (
        <Dialog title={'Discard v' + version.version_no + '?'} close={close} locked={task.busy}>
          <div className="stack">
            <p>
              This version of <strong>{version.title}</strong> will no longer be available. Other versions and the
              active page stay unchanged.
            </p>
            <ErrorNotice error={task.error} />
            <div className="actions">
              <button disabled={task.busy} onClick={close}>
                Cancel
              </button>
              <button
                className="primary danger"
                disabled={task.busy}
                aria-disabled={checking || task.busy}
                onClick={() =>
                  !checking &&
                  task.run(async () => {
                    await mutate('/submissions/' + version.submission_id + '/discard', {})
                    go('/drafts', true)
                    refresh('Version discarded')
                  })
                }
              >
                Discard version
              </button>
            </div>
          </div>
        </Dialog>
      )}
    </div>
  )
}
