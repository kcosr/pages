import { useState } from 'react'
import { Eye, FileText, ShieldAlert } from 'lucide-react'
import { get, mutate, post, query } from '../app/api'
import { Dialog, ErrorNotice, HelpLink, useAction, useList, useRead } from '../app/ui'
import { can, type HistoryTarget, useApp } from '../app/model'
import { Changes } from '../versions/Comparison'
import { decode, loadFile, textual, type Package, type FileMeta } from '../versions/files'
import {
  ActivateDialog,
  Badge,
  Identity,
  detail,
  versionPath,
  type Listing,
  type Numbered,
} from '../versions/Version'
import { Frame } from './Frame'

type Activation = {
  activation_no: number
  version_no: number
  actor: string
  agent: boolean
  credential: string
  activated_at: string
}
type Impact = { versions: number[]; affects_live: boolean; link_count: number; preconditions: object }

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
        beforeLabel="first version"
        afterLabel="second version"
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
function Comparison({ page, first, second }: { page: string; first: number; second: number }) {
  const url = (n: number) => query('/pages/' + page + '/files', { version_no: n })
  const old = useRead<Package>(url(first))
  const live = useRead<Package>(url(second))
  if (!old.data || !live.data) return old.status ?? live.status
  const files = new Map(live.data.files.map((f) => [f.path, f]))
  const prior = new Map(old.data.files.map((f) => [f.path, f]))
  const paths = [...new Set([...files.keys(), ...prior.keys()])].filter(
    (p) => files.get(p)?.sha256 !== prior.get(p)?.sha256,
  )
  return (
    <div className="stack compact">
      <p>
        Changes from v{first} to v{second}
      </p>
      {paths.length === 0 && <small>Identical packages</small>}
      {paths.map((path) => (
        <CompareFile
          key={path}
          old={prior.get(path)}
          file={files.get(path)}
          url={url(first)}
          liveUrl={url(second)}
        />
      ))}
    </div>
  )
}

export function HistoryDialog({ item }: { item: HistoryTarget }) {
  const { open, go, refresh, selected } = useApp()
  const base = '/pages/' + item.id
  const [timeline, showTimeline] = useState(false)
  const list = useList<Listing>(base + '/versions')
  const activations = useList<Activation>(timeline ? base + '/activations' : null)
  const [target, set] = useState<{ version: Listing; impact: Impact }>()
  const [reason, type] = useState('')
  const [preview, show] = useState<Listing>()
  const [candidate, select] = useState<Numbered>()
  const [comparison, compare] = useState<{ first: number; second: number }>()
  const action = useAction()
  const active = list.items[0]?.active_version
  const blocked = item.active_version === active && item.live_withdrawn
  const available = list.items.filter((r) => !r.withdrawn)
  const other = (row: Listing) =>
    active && !blocked && active !== row.version_no
      ? active
      : available.find((r) => r.version_no !== row.version_no)?.version_no
  function reset() {
    set(undefined)
    type('')
    select(undefined)
    show(undefined)
    compare(undefined)
    action.clear()
  }
  if (candidate)
    return (
      <ActivateDialog
        version={candidate}
        close={reset}
        reload={() => {
          reset()
          list.retry()
          refresh()
        }}
      />
    )
  if (preview)
    return (
      <Dialog title="Preview" large close={reset}>
        <Frame target={{ submission_id: preview.submission_id }} />
      </Dialog>
    )
  return (
    <Dialog title="Version history" close={() => open(null)} large={!!comparison} locked={action.busy}>
      <div className="stack">
        <div className="row">
          <strong className="grow">{item.title}</strong>
          <HelpLink article="versions" />
        </div>
        <ErrorNotice
          error={action.error}
          retry={
            target
              ? undefined
              : () => {
                  reset()
                  list.retry()
                }
          }
        />
        {target ? (
          <form
            className="stack"
            onSubmit={(e) => {
              e.preventDefault()
              void action.run(async () => {
                await mutate(base + '/versions/' + target.version.version_no + '/withdraw', {
                  preconditions: target.impact.preconditions,
                  reason,
                })
                if (selected?.id === item.id) go('/')
                open(null)
                refresh('Package withdrawn')
              })
            }}
          >
            <p className="notice error">
              <ShieldAlert />
              <span>
                Withdrawal permanently blocks {target.impact.versions.map((n) => 'v' + n).join(', ')} and any
                identical private drafts on this page.{' '}
                {target.impact.link_count === 0
                  ? 'No sharing links are affected.'
                  : target.impact.link_count === 1
                    ? 'One sharing link will stop working.'
                    : target.impact.link_count + ' sharing links will stop working.'}
                {target.impact.affects_live && ' Readers will lose access to the active page.'}
              </span>
            </p>
            <label>
              Reason
              <textarea required maxLength={500} value={reason} onChange={(e) => type(e.target.value)} />
            </label>
            <div className="actions">
              <button type="button" onClick={reset}>
                Cancel
              </button>
              <button className="primary danger" disabled={action.busy || !reason.trim()}>
                Withdraw package
              </button>
            </div>
          </form>
        ) : comparison ? (
          <>
            <div className="row wrap">
              {(['first', 'second'] as const).map((key) => (
                <label className="grow" key={key}>
                  {key === 'first' ? 'From version' : 'To version'}
                  <select
                    value={comparison[key]}
                    onChange={(e) => compare({ ...comparison, [key]: Number(e.target.value) })}
                  >
                    {!available.some((r) => r.version_no === comparison[key]) && (
                      <option value={comparison[key]}>v{comparison[key]}</option>
                    )}
                    {available.map((r) => (
                      <option key={r.version_no} value={r.version_no}>
                        v{r.version_no}
                        {r.status === 'active' ? ' · Active' : ''}
                      </option>
                    ))}
                  </select>
                </label>
              ))}
              {list.more}
            </div>
            <Comparison key={comparison.first + '-' + comparison.second} page={item.id} {...comparison} />
            <button onClick={reset}>Back to history</button>
          </>
        ) : (
          <>
            <div className="row wrap tabs">
              <button aria-pressed={!timeline} onClick={() => showTimeline(false)}>
                Versions
              </button>
              <button aria-pressed={timeline} onClick={() => showTimeline(true)}>
                Activation timeline
              </button>
            </div>
            {timeline ? (
              <>
                {activations.status}
                {activations.items.map((event) => (
                  <div key={event.activation_no} className="stack compact block">
                    <div className="row">
                      <strong className="grow">Activated v{event.version_no}</strong>
                      <span className="tag">Activation {event.activation_no}</span>
                    </div>
                    <Identity
                      author={event.actor}
                      agent={event.agent}
                      credential={event.credential}
                      date={event.activated_at}
                    />
                  </div>
                ))}
                {activations.data && !activations.items.length && <small>No versions have been activated.</small>}
                {activations.more}
              </>
            ) : (
              <>
                {list.status}
                {list.items.map((row) => (
                  <section className="stack compact block version-row" key={row.submission_id}>
                    <div className="row wrap">
                      <strong>v{row.version_no}</strong>
                      <Badge state={row.status} withdrawn={row.withdrawn} />
                    </div>
                    <Identity
                      author={row.author}
                      credential={row.credential}
                      agent={row.agent}
                      date={row.submitted_at}
                    />
                    {row.message && <p>{row.message}</p>}
                    {!row.withdrawn && (
                      <div className="row wrap">
                        <button onClick={() => go(versionPath(row.submission_id))}>
                          <FileText />
                          Details
                        </button>
                        <button
                          onClick={() =>
                            row.status === 'saved' ? show(row) : go('/p/' + item.id + '/history/' + row.version_no)
                          }
                        >
                          <Eye />
                          Preview
                        </button>
                        {other(row) != null && (
                          <button onClick={() => compare({ first: other(row)!, second: row.version_no })}>
                            Compare
                          </button>
                        )}
                        {can(item, 'activate') && row.status !== 'active' && (
                          <button
                            className="border"
                            disabled={action.busy}
                            onClick={() =>
                              action.run(async () => {
                                const result = await get<Numbered>(detail(row.submission_id))
                                if (result.activation_no !== row.activation_no)
                                  throw new Error(
                                    'The active version changed. Reload history before activating this version.',
                                  )
                                if (!result.can_activate || result.withdrawn)
                                  throw new Error(result.author_warning || 'This version cannot be activated.')
                                select(result)
                              })
                            }
                          >
                            Activate
                          </button>
                        )}
                        {can(item, 'withdraw') && row.status !== 'saved' && (
                          <button
                            className="danger"
                            disabled={action.busy}
                            onClick={() =>
                              action.run(async () => {
                                const impact = await post<Impact>(
                                  base + '/versions/' + row.version_no + '/withdraw-preview',
                                )
                                set({ version: row, impact })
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
                {list.data && !list.items.length && <small>No available versions.</small>}
                {list.more}
              </>
            )}
          </>
        )}
      </div>
    </Dialog>
  )
}
