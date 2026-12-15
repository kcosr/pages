import { useState } from 'react'
import { ArrowLeft, Check, ChevronRight, Eye, FilePenLine, History, ShieldAlert, X } from 'lucide-react'
import { Failure, mutate, query } from '../app/api'
import { useApp } from '../app/model'
import { Dialog, ErrorNotice, HelpLink, shortDate, useAction, useList, useRead } from '../app/ui'
import { Frame } from '../viewer/Frame'
import { Empty } from '../library/Library'
import { Changes, type Change } from './Comparison'

export type Draft = {
  project_id: string | null
  parent_id: string | null
  page_id: string
  title: string
  submission_id: string
  manifest_hash: string
  author: string
  credential: string
  message: string | null
  submitted_at: string
  status: string
  review_reason: string | null
  base_revision: number | null
  published_revision: number | null
  live_revision: number | null
  decision_note: string | null
  can_review: boolean
  can_edit: boolean
  withdrawn: boolean
}
type Review = Draft & {
  preconditions: { item_version: number }
  files: Change[]
  warnings: string[]
  audience: { shared: boolean; live_links: number; grant_count: number; grants: { name: string; role: string }[] }
  author_warning: string | null
  can_publish: boolean
  can_trash: boolean
  expected_version: number
  live_withdrawn: boolean
}

export function Drafts() {
  const { go, change, projects, session } = useApp()
  const [tab, setTab] = useState('pending')
  const [project, setProject] = useState('')
  const list = useList<Draft>(query('/drafts', { status: tab, project_id: project }), change)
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
        <HelpLink article="review" />
      </div>
      <div className="row wrap tabs">
        {[
          ['pending', 'Pending review'],
          ['working', 'My working drafts'],
          ['closed', 'Closed'],
        ].map(([key, label]) => (
          <button key={key} aria-pressed={tab === key} onClick={() => setTab(key!)}>
            {label}
          </button>
        ))}
      </div>
      {list.status ??
        (list.items.length ? (
          <div className="entries">
            {list.items.map((draft) => (
              <button
                type="button"
                className="proposal"
                key={draft.submission_id}
                onClick={() =>
                  go(
                    tab === 'working'
                      ? query('/p/' + draft.page_id + '/edit', { draft: draft.submission_id })
                      : '/review/' + draft.submission_id,
                  )
                }
              >
                <FilePenLine />
                <span className="grow">
                  <strong>{draft.title}</strong>
                  <small>
                    {draft.author} · {draft.base_revision ? 'Based on v' + draft.base_revision : 'New page'} ·{' '}
                    {shortDate(draft.submitted_at)}
                  </small>
                  {draft.message && <small>{draft.message}</small>}
                </span>
                <span className="tag">
                  {tab === 'working'
                    ? 'Continue draft'
                    : tab === 'pending'
                      ? draft.can_review
                        ? 'Review'
                        : 'Pending'
                      : draft.status}
                </span>
                <ChevronRight />
              </button>
            ))}
          </div>
        ) : (
          <Empty
            title={
              { working: 'No private drafts', closed: 'No closed drafts', pending: 'Nothing awaiting review' }[
                tab
              ]!
            }
          />
        ))}
      {list.more}
    </div>
  )
}

export function ReviewScreen() {
  const { route, go, refresh, open } = useApp()
  const [preview, show] = useState(false)
  const [decision, decide] = useState<'publish' | 'reject'>()
  const [note, set] = useState('')
  const action = useAction()
  const endpoint = '/submissions/' + route.id
  const review = useRead<Review>(endpoint + '/review')
  const proposal = review.data
  if (!proposal) return review.status
  const stale = proposal.base_revision !== proposal.live_revision
  const pending = proposal.status === 'pending'
  return (
    <div className="sheet stack review">
      <div className="row">
        <button onClick={() => go('/drafts')}>
          <ArrowLeft />
          Drafts
        </button>
        <span className="grow" />
        <HelpLink article="review" />
      </div>
      <div className="row wrap">
        <h1 className="grow">{proposal.title}</h1>
        <span className="tag">{proposal.status}</span>
        {pending && !proposal.withdrawn && (
          <button className="border" onClick={() => show(true)}>
            <Eye />
            Preview
          </button>
        )}
      </div>
      <div>
        <strong>{proposal.author}</strong> · {proposal.credential} · {shortDate(proposal.submitted_at)}
        <small>
          {proposal.base_revision === null ? 'First publication' : 'Based on v' + proposal.base_revision}
          {proposal.review_reason && ' · ' + proposal.review_reason.replaceAll('_', ' ')}
        </small>
      </div>
      {proposal.message && <p>{proposal.message}</p>}
      {proposal.decision_note && <div className="notice">{proposal.decision_note}</div>}
      {proposal.author_warning && (
        <p className="notice error">
          <ShieldAlert />
          {proposal.author_warning}
        </p>
      )}
      {proposal.warnings?.map((warning, i) => (
        <p className="notice" key={i}>
          {warning}
        </p>
      ))}
      {pending && stale && (
        <p className="notice error">
          This draft is behind the live version. Compare with the current page and prepare a fresh submission
          before publishing.
        </p>
      )}
      {proposal.audience && (
        <section className="review-audience stack compact">
          <h2>Who will see it</h2>
          <p>
            {proposal.audience.shared ? 'Shared audience' : 'Private audience'} · {proposal.audience.live_links}{' '}
            live links · {proposal.audience.grant_count} grants
          </p>
          {proposal.audience.grants.map((grant, i) => (
            <span key={i}>
              {grant.name} · {grant.role}
            </span>
          ))}
          {proposal.audience.live_links > 0 && (
            <small>Every live link follows this publication. Snapshots keep their original revision.</small>
          )}
        </section>
      )}
      <div className="row wrap actions">
        {proposal.can_edit && pending && (
          <button
            className="border"
            onClick={() =>
              go(query('/p/' + proposal.page_id + '/edit', { draft: proposal.submission_id, from: 'proposal' }))
            }
          >
            <FilePenLine />
            Edit a copy
          </button>
        )}
        {proposal.can_trash && proposal.status === 'rejected' && proposal.live_revision === null && (
          <button
            className="danger border"
            onClick={() =>
              open({
                type: 'trash',
                item: {
                  id: proposal.page_id,
                  project_id: proposal.project_id,
                  title: proposal.title,
                  version: proposal.expected_version,
                },
              })
            }
          >
            Move to Trash
          </button>
        )}
        {!!proposal.live_revision && !proposal.live_withdrawn && (
          <button onClick={() => go('/p/' + proposal.page_id)}>
            <History />
            Open current
          </button>
        )}
        {proposal.can_review && pending && (
          <>
            <button className="danger border" onClick={() => decide('reject')}>
              <X />
              Reject
            </button>
            <button
              className="primary"
              disabled={!proposal.can_publish || stale}
              onClick={() => decide('publish')}
            >
              <Check />
              Publish
            </button>
          </>
        )}
      </div>
      {proposal.files && (
        <section className="stack compact">
          <h2>Changes</h2>
          <small>Source previews are limited in size. Review the package before running a preview.</small>
          {proposal.files.map((file) => (
            <Changes
              file={file}
              key={file.path}
              before={
                file.old_size != null && file.old_sha256 && !proposal.live_withdrawn && proposal.live_revision
                  ? {
                      url: query('/pages/' + proposal.page_id + '/files', { revision: proposal.live_revision }),
                      file: { path: file.path, size: file.old_size, sha256: file.old_sha256 },
                    }
                  : undefined
              }
              after={file.change === 'removed' ? undefined : { url: endpoint + '/files', file }}
            />
          ))}
          <small className="mono">SHA-256 · {proposal.manifest_hash}</small>
        </section>
      )}
      {preview && (
        <Dialog title="Preview" large close={() => show(false)}>
          <Frame target={{ submission_id: proposal.submission_id }} />
        </Dialog>
      )}
      {decision && (
        <Dialog
          title={decision === 'publish' ? 'Publish this draft?' : 'Reject this draft?'}
          close={() => decide(undefined)}
          locked={action.busy}
        >
          <form
            className="stack"
            onSubmit={(e) => {
              e.preventDefault()
              void action.run(async () => {
                await mutate(endpoint + '/' + decision, {
                  preconditions: proposal.preconditions,
                  note: note || undefined,
                })
                go(decision === 'publish' ? '/p/' + proposal.page_id : '/drafts')
                refresh(
                  decision === 'publish' ? 'Published v' + ((proposal.live_revision ?? 0) + 1) : 'Draft rejected',
                )
              })
            }}
          >
            <p>
              {decision === 'publish'
                ? 'Publish the reviewed package as v' +
                  ((proposal.live_revision ?? 0) + 1) +
                  ' of ' +
                  proposal.title +
                  '?'
                : 'The published page will remain unchanged.'}
            </p>
            <label>
              {decision === 'reject' ? 'Reason' : 'Publication note (optional)'}
              <textarea
                rows={3}
                maxLength={2000}
                required={decision === 'reject'}
                value={note}
                onChange={(e) => set(e.target.value)}
              />
            </label>
            <ErrorNotice
              error={action.error}
              retry={() => {
                decide(undefined)
                action.clear()
                review.retry()
              }}
            />
            {action.error instanceof Failure && action.error.code === 'title_unavailable' && (
              <button
                type="button"
                onClick={() => {
                  const title = window.prompt('Choose a different title', proposal.title)
                  if (!title || title === proposal.title) return
                  void action.run(async () => {
                    await mutate(
                      '/items/' + proposal.page_id,
                      { title, expected_version: proposal.preconditions.item_version },
                      'PATCH',
                    )
                    decide(undefined)
                    review.retry()
                  })
                }}
              >
                Rename page
              </button>
            )}
            <div className="actions">
              <button type="button" onClick={() => decide(undefined)}>
                Cancel
              </button>
              <button
                className={'primary ' + (decision === 'reject' ? 'danger' : '')}
                disabled={action.busy || (decision === 'reject' && !note.trim())}
              >
                {decision === 'publish' ? 'Publish revision' : 'Reject draft'}
              </button>
            </div>
          </form>
        </Dialog>
      )}
    </div>
  )
}
