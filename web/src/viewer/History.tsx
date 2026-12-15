import { useState } from 'react'
import { Eye, History, ShieldAlert } from 'lucide-react'
import { mutate, post, query } from '../app/api'
import { Dialog, ErrorNotice, HelpLink, shortDate, useAction, useList, useRead } from '../app/ui'
import { can, href, type Item, useApp } from '../app/model'
import type { Draft } from '../review/Review'
import { Changes } from '../review/Comparison'
import { decode, loadFile, textual, type Package, type FileMeta } from '../review/files'

type Revision = {
  revision: number
  author: string
  publisher: string
  published_at: string
  message: string | null
  withdrawn: boolean
  restore_revision: number | null
}
type Impact = { revisions: number[]; link_count: number; preconditions: object }

function CompareFile({
  old,
  file,
  url,
  liveUrl,
}: {
  old?: FileMeta
  file?: FileMeta
  url: string
  liveUrl: string
}) {
  const [opened, set] = useState(false)
  const [older, setOld] = useState<string>()
  const [newer, setNew] = useState<string>()
  const task = useAction()
  const name = (file ?? old)!.path
  const kind = !old ? 'added' : !file ? 'removed' : 'changed'
  if (opened)
    return (
      <Changes
        expanded
        beforeLabel="earlier revision"
        afterLabel="current revision"
        file={{
          ...(file ?? old)!,
          change: kind,
          old_text: older,
          new_text: newer,
          truncated: textual(name) && ((old?.size ?? 0) > 65536 || (file?.size ?? 0) > 65536),
        }}
        before={old ? { url, file: old } : undefined}
        after={file ? { url: liveUrl, file } : undefined}
      />
    )
  return (
    <div>
      <button
        disabled={task.busy}
        onClick={() =>
          task.run(async () => {
            if (textual(name)) {
              if (old && old.size <= 65536) setOld(decode(await loadFile(url, old)))
              if (file && file.size <= 65536) setNew(decode(await loadFile(liveUrl, file)))
            }
            set(true)
          })
        }
      >
        {kind} · {name}
      </button>
      <ErrorNotice error={task.error} />
    </div>
  )
}
function Comparison({ item, revision }: { item: Item; revision: number }) {
  const url = (n: number) => query('/pages/' + item.id + '/files', { revision: n })
  const old = useRead<Package>(url(revision))
  const live = useRead<Package>(url(item.live_no!))
  if (!old.data || !live.data) return old.status ?? live.status
  const files = new Map(live.data.files.map((f) => [f.path, f]))
  const prior = new Map(old.data.files.map((f) => [f.path, f]))
  const paths = [...new Set([...files.keys(), ...prior.keys()])].filter(
    (p) => files.get(p)?.sha256 !== prior.get(p)?.sha256,
  )
  return (
    <div className="stack compact">
      <p>
        Changes from v{revision} to v{item.live_no}
      </p>
      {paths.length === 0 && <small>Identical packages</small>}
      {paths.map((path) => (
        <CompareFile
          key={path}
          old={prior.get(path)}
          file={files.get(path)}
          url={url(revision)}
          liveUrl={url(item.live_no!)}
        />
      ))}
    </div>
  )
}

export function HistoryDialog({ item }: { item: Item }) {
  const { open, go, refresh, selected } = useApp()
  const base = '/pages/' + item.id
  const list = useList<Revision>(base + '/revisions')
  const [target, set] = useState<Revision>()
  const [impact, preview] = useState<Impact>()
  const [compare, choose] = useState<number>()
  const [reason, type] = useState('')
  const action = useAction()
  return (
    <Dialog title="Revision history" close={() => open(null)} large={!!compare} locked={action.busy}>
      <div className="stack">
        <div className="row">
          <strong className="grow">{item.title}</strong>
          <HelpLink article="review" />
        </div>
        <ErrorNotice error={action.error} />
        {target ? (
          <form
            className="stack"
            onSubmit={(e) => {
              e.preventDefault()
              void action.run(async () => {
                if (impact) {
                  await mutate(base + '/revisions/' + target.revision + '/withdraw', {
                    preconditions: impact.preconditions,
                    reason,
                  })
                  if (selected?.id === item.id) go('/')
                  open(null)
                  refresh('Package withdrawn')
                } else {
                  const result = await mutate<Draft>(base + '/restores', {
                    revision: target.revision,
                    expected_revision: item.live_no,
                    draft_only: true,
                    message: 'Restore v' + target.revision,
                  })
                  go('/review/' + result.submission_id)
                }
              })
            }}
          >
            {impact ? (
              <>
                <p className="notice error">
                  <ShieldAlert />
                  Withdrawing this package blocks every copy in revisions {impact.revisions.join(', ')} and affects{' '}
                  {impact.link_count} links. This cannot be undone.
                </p>
                <label>
                  Reason
                  <textarea required value={reason} onChange={(e) => type(e.target.value)} />
                </label>
              </>
            ) : (
              <p>
                Submit v{target.revision} for review? Publishing it creates a new revision while preserving all
                history.
              </p>
            )}
            <div className="actions">
              <button
                type="button"
                onClick={() => {
                  set(undefined)
                  preview(undefined)
                  action.clear()
                }}
              >
                Cancel
              </button>
              <button className={'primary ' + (impact ? 'danger' : '')} disabled={action.busy}>
                {impact ? 'Withdraw package' : 'Create restore draft'}
              </button>
            </div>
          </form>
        ) : compare ? (
          <>
            <Comparison item={item} revision={compare} />
            <button onClick={() => choose(undefined)}>Back to history</button>
          </>
        ) : (
          <>
            {list.status}
            {list.items.map((r) => (
              <section className="stack compact block" key={r.revision}>
                <div className="row wrap">
                  <strong>v{r.revision}</strong>
                  {r.withdrawn ? (
                    <span className="tag danger">Withdrawn</span>
                  ) : (
                    item.live_no === r.revision && <span className="tag good">Current</span>
                  )}
                  <small>{shortDate(r.published_at)}</small>
                </div>
                {r.message && <p>{r.message}</p>}
                <small>
                  Submitted by {r.author} · Published by {r.publisher}
                </small>
                {!r.withdrawn && (
                  <div className="row wrap">
                    <button onClick={() => go(href(item) + '/history/' + r.revision)}>
                      <Eye />
                      Preview
                    </button>
                    {item.live_no && !item.live_withdrawn && item.live_no !== r.revision && (
                      <button onClick={() => choose(r.revision)}>Compare</button>
                    )}
                    {can(item, 'review') && item.live_no !== r.revision && (
                      <button onClick={() => set(r)}>
                        <History />
                        Restore
                      </button>
                    )}
                    {can(item, 'withdraw') && (
                      <button
                        className="danger"
                        disabled={action.busy}
                        onClick={() =>
                          action.run(async () => {
                            preview(await post<Impact>(base + '/revisions/' + r.revision + '/withdraw-preview'))
                            set(r)
                          })
                        }
                      >
                        Withdraw
                      </button>
                    )}
                  </div>
                )}
              </section>
            ))}
            {list.more}
          </>
        )}
      </div>
    </Dialog>
  )
}
