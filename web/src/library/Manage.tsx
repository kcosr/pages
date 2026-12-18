import { ActivationPolicy } from '../access/ActivationPolicy'
import { Sharing, AccessDetails } from '../access/Sharing'
import { HistoryDialog } from '../viewer/History'
import { useState } from 'react'
import {
  ArrowUp,
  BookUser,
  ChevronRight,
  FilePenLine,
  Folder,
  FolderInput,
  FolderPlus,
  History,
  Link2,
  MoveRight,
  Pencil,
  Share2,
  Bot,
  Trash2,
} from 'lucide-react'
import { Failure, mutate, post, query } from '../app/api'
import {
  can,
  destination,
  href,
  useApp,
  type Batch,
  type Container,
  type Destination,
  type Item,
  type Modal,
  type TrashItem,
} from '../app/model'
import { bytes, Dialog, ErrorNotice, HelpLink, IconButton, useAction, useList, useRead } from '../app/ui'

function ActionMenu({ item }: { item: Item }) {
  const { go, open, session } = useApp()
  const page = item.kind === 'page'
  return (
    <Dialog title={item.title} close={() => open(null)}>
      <div className="stack options">
        <button onClick={() => go(href(item))}>
          {page ? <ChevronRight /> : <Folder />}Open {item.kind}
        </button>
        {can(item, 'submit') && (
          <button onClick={() => go(href(item) + '/edit')}>
            <FilePenLine />
            Edit source
          </button>
        )}
        {can(item, 'history') && (
          <button onClick={() => open({ type: 'history', item })}>
            <History />
            Version history
          </button>
        )}
        {item.role === 'owner' && (
          <button onClick={() => open({ type: 'policy', target: item })}>
            <Bot />
            Agent activation
          </button>
        )}
        {can(item, 'create_folder') && (
          <button onClick={() => open({ type: 'folder', destination: destination(item) })}>
            <FolderPlus />
            New subfolder
          </button>
        )}
        {can(item, 'create_page') && (
          <button onClick={() => go(query('/new', { project: item.project_id, folder: item.id }))}>
            <FilePenLine />
            New page
          </button>
        )}
        {can(item, 'rename') && (
          <button onClick={() => open({ type: 'rename', item })}>
            <Pencil />
            Rename
          </button>
        )}
        {can(item, 'move') && (
          <button onClick={() => open({ type: 'move', item })}>
            <FolderInput />
            Move to folder
          </button>
        )}
        {can(item, 'share') && (session.multi_user || (page && session.public_links)) && (
          <button onClick={() => open({ type: 'share', item })}>
            <Share2 />
            Share
          </button>
        )}
        {session.multi_user && (
          <button onClick={() => open({ type: 'access', item })}>
            <BookUser />
            Why can I see this?
          </button>
        )}
        <button
          onClick={async () => {
            try {
              await navigator.clipboard.writeText(location.origin + href(item))
              open(null)
            } catch {
              window.prompt('Private address', location.origin + href(item))
            }
          }}
        >
          <Link2 />
          Copy private address
        </button>
        {can(item, 'trash') && (
          <button className="danger" onClick={() => open({ type: 'trash', item })}>
            <Trash2 />
            Move to Trash
          </button>
        )}
      </div>
    </Dialog>
  )
}

function NameDialog({ item, dest }: { item?: Item; dest?: Destination }) {
  const { open, refresh } = useApp()
  const [name, set] = useState(item?.title ?? '')
  const action = useAction()
  return (
    <Dialog title={item ? 'Rename ' + item.kind : 'New folder'} close={() => open(null)} locked={action.busy}>
      <form
        className="stack"
        onSubmit={(e) => {
          e.preventDefault()
          void action.run(async () => {
            if (item) await mutate('/items/' + item.id, { title: name, expected_version: item.version }, 'PATCH')
            else if (dest)
              await mutate('/folders', { title: name, project_id: dest.project_id, parent_id: dest.parent_id })
            refresh(item ? 'Renamed' : 'Folder created')
            open(null)
          })
        }}
      >
        {dest && <small>Inside {dest.title}</small>}
        <label>
          Name
          <input autoFocus required maxLength={180} value={name} onChange={(e) => set(e.target.value)} />
        </label>
        <ErrorNotice error={action.error} />
        <div className="actions">
          <button type="button" onClick={() => open(null)}>
            Cancel
          </button>
          <button className="primary" disabled={!name.trim() || name === item?.title || action.busy}>
            {item ? 'Rename' : 'Create folder'}
          </button>
        </div>
      </form>
    </Dialog>
  )
}

type Grant = { display_name: string; role: string }
type Impact = {
  confirmation: string
  count: number
  title: string
  history_count: number
  draft_count: number
  link_count: number
  grant_count: number
  bytes: number
  transfer: boolean
  activation_before: 'allow' | 'human' | null
  activation_after: 'allow' | 'human' | null
  reset_policies: number
  audience_changed: boolean
  before: Grant[]
  after: Grant[]
  items: Pick<Item, 'id' | 'title' | 'kind'>[]
  batches?: { id: string; title: string; kind: string; count: number }[]
  discarded_private_pages?: number
}

function Audience({ grants }: { grants: Grant[] }) {
  return grants.length ? (
    <ul>
      {grants.map((g, i) => (
        <li key={i}>
          {g.display_name} · {g.role}
        </li>
      ))}
    </ul>
  ) : (
    <small>No additional grants</small>
  )
}
function count(value: number, word: string, plural = word + 's') {
  return value + ' ' + (value === 1 ? word : plural)
}

function ImpactView({ impact }: { impact: Impact }) {
  return (
    <div className="stack compact">
      <span>
        {count(impact.count, 'item')} · {count(impact.history_count, 'version')} ·{' '}
        {count(impact.draft_count, 'draft')} · {bytes(impact.bytes)}
      </span>
      <span>
        {count(impact.grant_count, 'direct grant')} · {count(impact.link_count, 'link')}
      </span>
      {!!impact.discarded_private_pages && (
        <span>{count(impact.discarded_private_pages, 'page')} with only discarded private drafts</span>
      )}
      {!!impact.batches?.length && (
        <details open>
          <summary>{count(impact.batches.length, 'Trash batch', 'Trash batches')}</summary>
          <ul className="impact-list">
            {impact.batches.map((batch) => (
              <li key={batch.id}>
                {batch.title} · {batch.kind} · {count(batch.count, 'item')}
              </li>
            ))}
          </ul>
        </details>
      )}
      {impact.transfer && (
        <p className="notice error">
          This transfers the entire selection. Direct grants and sharing links will be removed. The new audience
          may read eligible history and source.
        </p>
      )}
      {impact.activation_after && impact.activation_before !== impact.activation_after && (
        <p className="notice">
          Configured agent activation {impact.activation_before ? 'changes' : 'after restore'} to{' '}
          {impact.activation_after === 'allow' ? 'people and authorized agents' : 'people only'}.
        </p>
      )}
      {impact.transfer && impact.reset_policies > 0 && (
        <small>
          This move clears {count(impact.reset_policies, 'activation policy', 'activation policies')}. Moved items
          inherit from their new location.
        </small>
      )}
      {impact.audience_changed && <strong>Access will change</strong>}
      <div className="columns">
        <div>
          <b>Before</b>
          <Audience grants={impact.before} />
        </div>
        <div>
          <b>After</b>
          <Audience grants={impact.after} />
        </div>
      </div>
      {impact.items.length > 0 && (
        <details>
          <summary>View affected items</summary>
          <ul className="impact-list">
            {impact.items.map((item) => (
              <li key={item.id}>
                {item.title} · {item.kind}
              </li>
            ))}
          </ul>
        </details>
      )}
    </div>
  )
}

function DestinationPicker({
  value,
  set,
  lockProject,
}: {
  value: Destination
  set: (next: Destination) => void
  lockProject: boolean
}) {
  const { projects, session } = useApp()
  const rows = useList<Item, Container>(
    query(
      '/items',
      value.parent_id
        ? { parent_id: value.parent_id }
        : value.project_id
          ? { project_id: value.project_id }
          : { shared: true },
    ),
  )
  const parent = rows.data?.folder?.path.at(-1)
  return (
    <div className="stack compact">
      {session.multi_user && !lockProject && (
        <select
          aria-label="Destination project"
          value={value.project_id ?? ''}
          onChange={(e) => {
            const project = projects.find((p) => p.id === e.target.value)
            set({ project_id: project?.id ?? null, parent_id: null, title: project?.name ?? 'Shared with me' })
          }}
        >
          {projects.map((project) => (
            <option key={project.id} value={project.id}>
              {project.name}
            </option>
          ))}
          <option value="">Shared with me</option>
        </select>
      )}
      <div className="row">
        {value.parent_id && (
          <IconButton
            label="Parent folder"
            onClick={() =>
              set({
                project_id: value.project_id,
                parent_id: parent?.kind === 'folder' ? parent.id : null,
                title: parent?.title ?? 'Shared with me',
              })
            }
          >
            <ArrowUp />
          </IconButton>
        )}
        <strong>{rows.data?.path.map((s) => s.title).join(' / ') || value.title}</strong>
      </div>
      <div className="destination stack compact">
        {rows.status ?? (
          <>
            {rows.items
              .filter((i) => i.kind === 'folder')
              .map((folder) => (
                <button key={folder.id} type="button" onClick={() => set(destination(folder))}>
                  <Folder />
                  <span className="grow">{folder.title}</span>
                  <ChevronRight />
                </button>
              ))}
            {!rows.items.some((i) => i.kind === 'folder') && <small>No subfolders here</small>}
            {rows.more}
          </>
        )}
      </div>
    </div>
  )
}

type Operation =
  | Extract<Modal, { type: 'move' } | { type: 'restore' }>
  | { type: 'trash'; item: TrashItem }
  | { type: 'empty'; project: import('../app/model').Project }
function Confirmation({ modal }: { modal: Operation }) {
  const { open, projects, refresh, go, selected, session, route } = useApp()
  const item = 'item' in modal ? modal.item : undefined
  const batch: Batch | undefined = modal.type === 'restore' ? modal.batch : undefined
  const project = projects.find((p) => p.id === (batch?.project_id ?? item?.project_id))
  const [name, setName] = useState(batch?.title ?? '')
  const [dest, set] = useState<Destination>(
    modal.type === 'move' && modal.destination
      ? modal.destination
      : {
          project_id: project?.id ?? batch?.project_id ?? item?.project_id ?? null,
          parent_id: batch?.parent_id ?? null,
          title: batch?.parent_id ? 'Original folder' : (project?.name ?? 'Shared with me'),
        },
  )
  const original = useRead<Container>(
    batch?.parent_id && batch.parent_id === dest.parent_id
      ? query('/items', { parent_id: batch.parent_id, limit: 1 })
      : null,
  )
  const [choose, pick] = useState(modal.type === 'restore' || (modal.type === 'move' && !modal.destination))
  const [confirm, setConfirm] = useState('')
  const [impact, setImpact] = useState<Impact>()
  const action = useAction()
  const info = {
    move: ['Move to folder', 'Move'],
    trash: ['Move to Trash', 'Move to Trash'],
    restore: ['Restore from Trash', 'Restore'],
    empty: ['Empty Trash permanently', 'Empty Trash'],
  }[modal.type]
  const [title, button] = info
  const path =
    modal.type === 'empty'
      ? '/trash/empty'
      : batch
        ? '/trash/' + batch.batch_id + '/restore'
        : '/items/' + item!.id + '/' + modal.type
  const fields =
    modal.type === 'empty'
      ? { project_id: modal.project.id }
      : batch
        ? { title: name, parent_id: dest.parent_id }
        : {
            expected_version: item!.version,
            ...(modal.type === 'move' ? { project_id: dest.project_id, parent_id: dest.parent_id } : {}),
          }
  const preview = () =>
    action.run(async () => {
      setImpact(await post<Impact>(path + '-preview', fields))
      pick(false)
    })
  const commit = () =>
    action.run(async () => {
      if (!impact) return
      await mutate(path, { ...fields, confirmation: impact.confirmation })
      if (modal.type === 'trash' && route.type === 'versions') go('/drafts', true)
      else if (modal.type === 'trash' && impact.items.some((x) => x.id === selected?.id)) go('/')
      refresh({ move: 'Moved', trash: 'Moved to Trash', restore: 'Restored', empty: 'Trash emptied' }[modal.type])
      open(null)
    })
  return (
    <Dialog title={title!} close={() => open(null)} locked={action.busy}>
      <div className="stack">
        {modal.type === 'empty' ? (
          <>
            <p>
              Permanently remove all Trash in <strong>{modal.project.name}</strong>. This cannot be undone. Sign in
              again first if your last sign-in was over five minutes ago.
            </p>
            {impact && (
              <label>
                Type {modal.project.name} to confirm
                <input value={confirm} onChange={(e) => setConfirm(e.target.value)} />
              </label>
            )}
          </>
        ) : (
          <p>
            <strong>{item?.title ?? batch?.title}</strong>
            {modal.type === 'trash' ? (
              ' and its contents will leave the library. Sharing links will be revoked.'
            ) : (
              <>
                <MoveRight /> {original.data?.folder?.title ?? dest.title}
              </>
            )}
          </p>
        )}
        {choose && (
          <>
            {batch && (
              <label>
                Name after restore
                <input maxLength={180} value={name} onChange={(e) => setName(e.target.value)} />
              </label>
            )}
            {batch && (
              <button onClick={() => set({ ...dest, parent_id: null, title: project?.name ?? 'My pages' })}>
                Use project root
              </button>
            )}
            <DestinationPicker value={dest} set={set} lockProject={!!batch || !session.multi_user} />
          </>
        )}
        {impact && <ImpactView impact={impact} />}
        {!choose && (batch || modal.type === 'move') && (
          <button
            onClick={() => {
              setImpact(undefined)
              pick(true)
              action.clear()
            }}
          >
            Change destination
          </button>
        )}
        <ErrorNotice
          error={action.error}
          retry={
            action.error instanceof Failure && action.error.code === 'version_conflict'
              ? () => {
                  open(null)
                  refresh('The item changed. Review it and try again.')
                }
              : impact
                ? preview
                : undefined
          }
        />
        <div className="actions">
          <HelpLink article={modal.type === 'move' ? 'library' : 'recovery'} />
          <button onClick={() => open(null)} disabled={action.busy}>
            Cancel
          </button>
          {impact ? (
            <button
              className={'primary ' + (['empty', 'trash'].includes(modal.type) ? 'danger' : '')}
              onClick={commit}
              disabled={action.busy || (modal.type === 'empty' && confirm !== modal.project.name)}
            >
              {button}
            </button>
          ) : (
            <button
              className="primary"
              onClick={preview}
              disabled={action.busy || (choose && !dest.parent_id && !dest.project_id)}
            >
              Review changes
            </button>
          )}
        </div>
      </div>
    </Dialog>
  )
}

export function Manage({ modal }: { modal: Modal }) {
  const { open } = useApp()
  switch (modal.type) {
    case 'policy':
      return <ActivationPolicy target={modal.target} />
    case 'share':
      return <Sharing item={modal.item} />
    case 'project':
      return <Sharing project={modal.project} />
    case 'history':
      return <HistoryDialog item={modal.item} />
    case 'actions':
      return <ActionMenu item={modal.item} />
    case 'rename':
      return <NameDialog item={modal.item} />
    case 'folder':
      return <NameDialog dest={modal.destination} />
    case 'access':
      return (
        <Dialog title="Your access" close={() => open(null)}>
          <AccessDetails item={modal.item} />
        </Dialog>
      )
    case 'move':
    case 'restore':
      return <Confirmation modal={modal} />
    case 'empty':
      return <Confirmation modal={{ type: 'empty', project: modal.project }} />
    case 'trash':
      return <Confirmation modal={modal} />
    default:
      return null
  }
}
