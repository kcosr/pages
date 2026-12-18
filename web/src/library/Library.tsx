import { useEffect, useLayoutEffect, useRef, useState, type DragEvent, type ReactNode } from 'react'
import {
  ArrowUp,
  Bot,
  ChevronRight,
  Clock3,
  Ellipsis,
  FilePenLine,
  FileText,
  Folder,
  FolderPlus,
  Inbox,
  Link2,
  Plus,
  Search,
  Trash2,
  UsersRound,
  X,
} from 'lucide-react'
import { query } from '../app/api'
import {
  can,
  destination,
  href,
  useApp,
  type Batch,
  type Destination,
  type Item,
  type Project,
  type Segment,
} from '../app/model'
import { CopyValue, HelpLink, IconButton, shortDate, useDebounce, useList } from '../app/ui'

export function Empty({ title, children }: { title: string; children?: ReactNode }) {
  return (
    <div className="empty stack compact">
      <div className="empty-icon">
        <Inbox />
      </div>
      <h3>{title}</h3>
      <div className="sub">{children}</div>
    </div>
  )
}

// Ignore external drags and never trust a serialized payload as an item.
let dragging: Item | undefined
function drag(item: Item) {
  return {
    draggable: can(item, 'move'),
    onDragStart: (event: DragEvent) => {
      if (!can(item, 'move')) return
      dragging = item
      event.dataTransfer.effectAllowed = 'move'
      event.dataTransfer.setData('text/plain', item.title)
    },
    onDragEnd: () => {
      dragging = undefined
    },
  }
}
export function useDrop(target?: Destination) {
  const { open } = useApp()
  const [over, setOver] = useState(false)
  const possible = () => !!(target && dragging && dragging.id !== target.parent_id)
  return {
    'data-over': over,
    onDragOver: (event: DragEvent) => {
      if (target && dragging?.id === target.parent_id) event.stopPropagation()
      if (!possible()) return
      event.preventDefault()
      event.stopPropagation()
      event.dataTransfer.dropEffect = 'move'
      setOver(true)
    },
    onDragLeave: () => setOver(false),
    onDrop: (event: DragEvent) => {
      setOver(false)
      if (target && dragging?.id === target.parent_id) event.stopPropagation()
      if (!possible() || !dragging) return
      event.preventDefault()
      event.stopPropagation()
      open({ type: 'move', item: dragging, destination: target })
      dragging = undefined
    },
  }
}

let cachedHighlightQuery: string | undefined
let cachedHighlightPattern: RegExp | null = null

function highlightPattern(q?: string): RegExp | null {
  if (q === cachedHighlightQuery) return cachedHighlightPattern
  cachedHighlightQuery = q
  const words = q?.trim().split(/\s+/).filter(Boolean)
  cachedHighlightPattern = words?.length
    ? new RegExp(
        '(' +
          words
            .map((word) =>
              Array.from(word)
                .map((c) => '\\u{' + c.codePointAt(0)!.toString(16) + '}')
                .join(''),
            )
            .join('|') +
          ')',
        'iu',
      )
    : null
  return cachedHighlightPattern
}

export function Highlight({ title, q }: { title: string; q?: string }) {
  const match = highlightPattern(q)
  if (!match) return title
  return <>{title.split(match).map((part, index) => (index % 2 ? <mark key={index}>{part}</mark> : part))}</>
}

function Entry({ item, paths, q }: { item: Item; paths?: boolean; q?: string }) {
  const { go, open, session } = useApp()
  const drop = useDrop(item.kind === 'folder' ? destination(item) : undefined)
  const fullPath = item.path.map((segment) => segment.title).join(' / ')
  const Icon = item.kind === 'folder' ? Folder : FileText
  return (
    <div className="library-row row" {...drop} {...drag(item)}>
      <button className="item-link grow" data-selected={item.id} onClick={() => go(href(item))}>
        <Icon className={item.kind} />
        <span className="grow">
          <span className="entry-title">
            <Highlight title={item.title} q={q} />
          </span>
          {paths && (
            <small>
              {item.kind === 'folder' ? 'Folder' : 'Page'} · {fullPath || 'Shared with me'}
            </small>
          )}
          {item.excerpt && (
            <small className="excerpt">
              <Highlight title={item.excerpt} q={q} />
            </small>
          )}
        </span>
      </button>
      {item.active_version && <span className="sub">v{item.active_version}</span>}
      <time dateTime={item.changed_at} className="touch-hide sub">
        {shortDate(item.changed_at)}
      </time>
      {session.multi_user || item.allowed_actions.length > 1 ? (
        <IconButton label={'Actions for ' + item.title} onClick={() => open({ type: 'actions', item })}>
          <Ellipsis />
        </IconButton>
      ) : null}
    </div>
  )
}

export function Entries({ items, paths, q }: { items: Item[]; paths?: boolean; q?: string }) {
  return (
    <div className="entries">
      {items.map((item) => (
        <Entry key={item.id} item={item} paths={paths} q={q} />
      ))}
    </div>
  )
}

export function Explorer({
  folder,
  project,
  items,
  more,
}: {
  folder: Item | null
  project: Project | null
  items: Item[]
  more: ReactNode
}) {
  const { session, go, open } = useApp()
  const title = folder?.title ?? project?.name ?? 'My pages'
  const dest = { project_id: project?.id ?? null, parent_id: folder?.id ?? null, title }
  const current = folder ?? project
  const drop = useDrop(dest)
  const parent = folder?.path.at(-1)
  const canCreate = can(current, 'create_page')
  return (
    <div className="sheet stack" {...drop}>
      <div className="row wrap section-heading">
        {folder && (
          <IconButton label="Up one folder" onClick={() => go(parent ? href(parent) : '/shared')}>
            <ArrowUp />
          </IconButton>
        )}
        <h1 className="grow">{title}</h1>
        {folder && (
          <IconButton label="Folder actions" onClick={() => open({ type: 'actions', item: folder })}>
            <Ellipsis />
          </IconButton>
        )}
        {project && !folder && project.role === 'owner' && (
          <button
            className="border"
            onClick={() =>
              open({ type: 'policy', target: { id: project.id, title: project.name, kind: 'project' } })
            }
          >
            <Bot />
            Agent activation
          </button>
        )}
        {project && !folder && can(project, 'manage_members') && (
          <button className="border" onClick={() => open({ type: 'project', project })}>
            <UsersRound />
            Members
          </button>
        )}
        {can(current, 'create_folder') && (
          <button className="border" onClick={() => open({ type: 'folder', destination: dest })}>
            <FolderPlus />
            New folder
          </button>
        )}
        {canCreate && (
          <button
            className="primary"
            onClick={() => go(query('/new', { project: dest.project_id, folder: dest.parent_id }))}
          >
            <Plus />
            New page
          </button>
        )}
      </div>
      {items.length ? (
        <>
          <div className="row column-head">
            <span className="grow">Name</span>
            <span className="touch-hide">Last changed</span>
          </div>
          <Entries items={items} />
          {more}
        </>
      ) : (
        <Empty title={folder ? 'This folder is empty' : 'No active pages yet'}>
          {canCreate && (
            <>
              Create a page here or{' '}
              <a href="/help/publishing" target="_blank" rel="noreferrer">
                save a version with an agent
              </a>
              .
              <p>
                Private drafts and inactive versions appear in{' '}
                <button className="text" onClick={() => go('/drafts')}>
                  Drafts
                </button>
                .
              </p>
            </>
          )}
        </Empty>
      )}
      {session.multi_user && project && !folder && project.kind === 'shared' && (
        <small>{project.role} · shared project</small>
      )}
    </div>
  )
}

export function Collection({ shared }: { shared: boolean }) {
  const { change } = useApp()
  const list = useList<Item>(shared ? '/items?shared=true' : '/recent', change)
  return (
    <div className="sheet stack">
      <div className="row">
        <h1 className="grow">{shared ? 'Shared with me' : 'Recent'}</h1>
        {shared ? <UsersRound /> : <Clock3 />}
      </div>
      {list.status ??
        (list.items.length ? (
          <>
            <Entries items={list.items} paths />
            {list.more}
          </>
        ) : (
          <Empty title={shared ? 'No shared folders or pages' : 'Nothing opened recently'} />
        ))}
    </div>
  )
}

export type SearchState = {
  text: string
  kind: string
  scope: string
  body: boolean
  project?: string
  folder?: string
}
// A copied search contains just its active filters. The fragment is never sent
// with the initial site request and never inherits a viewer URL or ticket.
function readSearch(initial: SearchState) {
  const parameters = new URLSearchParams(location.hash.slice(1))
  const text = parameters.get('q')
  if (!text || text.length > 180) return initial
  const scope = parameters.get('scope')
  const kind = parameters.get('kind')
  const id = parameters.get('id')
  if (
    !kind ||
    !['folder', 'page', 'all'].includes(kind) ||
    !scope ||
    !['project', 'folder', 'library'].includes(scope)
  )
    return initial
  if (scope !== 'library' && (!id || !/^[a-zA-Z0-9_-]+$/.test(id))) return initial
  return {
    text,
    kind,
    scope,
    body: parameters.get('include_text') === 'true',
    project: scope === 'project' && id ? id : undefined,
    folder: scope === 'folder' && id ? id : undefined,
  }
}
export function SearchResults({ initial }: { initial: SearchState }) {
  const { session, projects, change, message } = useApp()
  const [state, set] = useState(() => readSearch(initial))
  const [copy, showCopy] = useState(false)
  const address = new URL('/search', location.origin)
  address.hash = query('', {
    q: state.text.trim(),
    scope: state.scope,
    kind: state.kind,
    include_text: session.index_text && state.body,
    id: state.scope === 'folder' ? state.folder : state.scope === 'project' ? state.project : undefined,
  }).slice(1)
  const q = useDebounce(state.text.trim())
  useEffect(() => {
    history.replaceState({ ...history.state, search: state }, '', location.pathname + location.search)
  }, [state])
  const list = useList<Item>(
    !q
      ? null
      : query('/search', {
          q,
          kind: state.kind,
          scope: state.scope,
          include_text: session.index_text && state.body,
          project_id: state.scope === 'project' ? state.project : undefined,
          folder_id: state.scope === 'folder' ? state.folder : undefined,
        }),
    change,
  )
  return (
    <div
      className="sheet stack"
      onKeyDown={(e) => {
        if (e.altKey || e.ctrlKey || e.metaKey || e.shiftKey || e.nativeEvent.isComposing) return
        const target = e.target as HTMLElement
        if (!target.matches('input[type=search], [data-selected]')) return
        const rows = Array.from(
          e.currentTarget.querySelectorAll<HTMLElement>('input[type=search], [data-selected]'),
        )
        if (rows.length === 1) return
        const index = rows.indexOf(target)
        if (index === 0 && e.key === 'Enter') {
          e.preventDefault()
          rows[1]?.click()
        } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
          e.preventDefault()
          rows[index + (e.key === 'ArrowDown' ? 1 : -1)]?.focus()
        }
      }}
    >
      <div className="row">
        <h1 className="grow">Search</h1>
        {state.text.trim() && (
          <IconButton
            label="Copy search link"
            onClick={async () => {
              try {
                await navigator.clipboard.writeText(address.href)
                message('Search link copied')
              } catch {
                showCopy(true)
              }
            }}
          >
            <Link2 />
          </IconButton>
        )}
        <HelpLink article="search" />
      </div>
      {copy && state.text.trim() && <CopyValue label="Search link" value={address.href} />}
      <label className="filter big-search">
        <Search />
        <input
          autoFocus
          type="search"
          aria-label="Search the library"
          placeholder="Search pages and folders"
          maxLength={180}
          value={state.text}
          onChange={(e) => set({ ...state, text: e.target.value })}
          onKeyDown={(e) => {
            if (e.key === 'Escape' && e.currentTarget.closest('dialog')) {
              e.preventDefault()
              e.stopPropagation()
              history.back()
            }
          }}
        />
        {state.text && (
          <IconButton label="Clear search" onClick={() => set({ ...state, text: '' })}>
            <X />
          </IconButton>
        )}
      </label>
      <div className="row wrap">
        <select
          aria-label="Search in"
          value={state.scope === 'project' ? state.project : state.scope}
          onChange={(e) => {
            const choice = e.target.value
            set(
              ['folder', 'library'].includes(choice)
                ? { ...state, scope: choice }
                : { ...state, scope: 'project', project: choice },
            )
          }}
        >
          <option value="library">Entire library</option>
          {state.scope === 'project' && !projects.some((p) => p.id === state.project) && (
            <option value={state.project}>Selected project</option>
          )}
          {state.folder && <option value="folder">This folder and subfolders</option>}
          {projects.map((project) => (
            <option key={project.id} value={project.id}>
              {project.name}
            </option>
          ))}
        </select>
        <select aria-label="Type" value={state.kind} onChange={(e) => set({ ...state, kind: e.target.value })}>
          <option value="all">Pages and folders</option>
          <option value="page">Pages</option>
          <option value="folder">Folders</option>
        </select>
        {session.index_text && (
          <label>
            <input
              type="checkbox"
              checked={state.body}
              onChange={(e) => set({ ...state, body: e.target.checked })}
            />
            Include page text
          </label>
        )}
      </div>
      {q !== state.text.trim() ? (
        <p role="status">Searching…</p>
      ) : !q ? (
        <p className="sub">Search by title across everything you can open.</p>
      ) : (
        (list.status ??
        (list.items.length ? (
          <>
            <Entries items={list.items} paths q={q} />
            {list.more}
          </>
        ) : (
          <Empty title="No matches">Try a shorter title or widen the search.</Empty>
        )))
      )}
    </div>
  )
}

export function Trash() {
  const { open, session, projects, change } = useApp()
  const [id, setId] = useState('')
  const list = useList<Batch, { discarded_private_pages: number }>(query('/trash', { project_id: id }), change)
  const discarded = list.data?.discarded_private_pages ?? 0
  const project = projects.find((p) => p.id === (id || (!session.multi_user && session.project_id)))
  return (
    <div className="sheet stack">
      <div className="row wrap">
        <h1 className="grow">Trash</h1>
        {session.multi_user && (
          <select aria-label="Trash in" value={id} onChange={(e) => setId(e.target.value)}>
            <option value="">All owned projects</option>
            {projects
              .filter((p) => p.role === 'owner')
              .map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name}
                </option>
              ))}
          </select>
        )}
        {session.allow_empty_trash && project && (list.items.length > 0 || discarded > 0) && (
          <button className="border danger" onClick={() => open({ type: 'empty', project })}>
            <Trash2 />
            Empty Trash
          </button>
        )}
      </div>
      {discarded > 0 && (
        <p className="notice">
          {discarded} page{discarded === 1 ? '' : 's'} with only discarded private drafts. These drafts cannot be
          restored.{' '}
          {!session.allow_empty_trash
            ? 'An administrator must enable Empty Trash before you can free this storage.'
            : !project
              ? 'Select one project to empty its Trash.'
              : 'Choose Empty Trash to free this storage.'}
        </p>
      )}
      {(!discarded || list.items.length > 0) && (
        <p className="sub">Restoring brings back content and history. Previous sharing links stay revoked.</p>
      )}
      {list.status ??
        (list.items.length ? (
          <div className="entries">
            {list.items.map((item) => (
              <div key={item.batch_id} className="row library-row">
                {item.kind === 'folder' ? <Folder /> : <FileText />}
                <div className="grow">
                  {item.title}
                  <small>
                    {item.count} item{item.count === 1 ? '' : 's'} · {shortDate(item.trashed_at)}
                  </small>
                </div>
                <button className="border" onClick={() => open({ type: 'restore', batch: item })}>
                  Restore
                </button>
              </div>
            ))}
          </div>
        ) : !discarded ? (
          <Empty title="Trash is empty" />
        ) : null)}
      {list.more}
    </div>
  )
}

export function Sidebar({ segments, shown }: { segments: Segment[]; shown: boolean }) {
  const { session, current, selected, route, projects, go, change } = useApp()
  const [filter, setFilter] = useState('')
  const [expanded, setExpanded] = useState<Set<string>>(new Set())
  const tree = useRef<HTMLDivElement>(null)
  const scroll = useRef(0)
  const projectId = current?.id
  const q = useDebounce(filter.trim(), 150)
  const pathKey = segments.map((s) => s.id).join(',')
  useEffect(() => {
    setExpanded((previous) => new Set([...previous, ...segments.map((s) => s.id)]))
  }, [pathKey])
  useLayoutEffect(() => {
    if (!filter && tree.current) tree.current.scrollTop = scroll.current
  }, [filter])
  const list = useList<Item>(
    shown && q
      ? query('/search', {
          scope: projectId ? 'project' : 'library',
          project_id: projectId,
          q,
          kind: 'all',
          include_text: false,
        })
      : null,
    change,
  )
  function filterTitles(text: string) {
    if (!filter) scroll.current = tree.current?.scrollTop ?? 0
    setFilter(text)
  }
  return (
    <>
      {session.multi_user && (
        <div className="project-pick">
          <select
            aria-label="Select project"
            value={projectId ?? ''}
            onChange={(e) => {
              filterTitles('')
              go(e.target.value ? '/projects/' + e.target.value : '/shared')
            }}
          >
            {projects.map((p) => (
              <option key={p.id} value={p.id}>
                {p.name}
              </option>
            ))}
            <option value="">Shared with me</option>
          </select>
        </div>
      )}
      <label className="filter">
        <Search />
        <input
          type="search"
          aria-label="Filter titles"
          placeholder="Filter titles"
          maxLength={180}
          value={filter}
          onChange={(e) => filterTitles(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Escape' && filter) {
              e.preventDefault()
              e.stopPropagation()
              filterTitles('')
            }
          }}
        />
        {filter && (
          <IconButton label="Clear filter" onClick={() => filterTitles('')}>
            <X />
          </IconButton>
        )}
      </label>
      <div className="tree scroll" ref={tree}>
        <div hidden={Boolean(filter.trim())}>
          {shown && (
            <Tree
              projectId={projectId}
              selectedId={selected?.id}
              expanded={expanded}
              toggle={(id) =>
                setExpanded((previous) => {
                  const next = new Set(previous)
                  if (!next.delete(id)) next.add(id)
                  return next
                })
              }
            />
          )}
        </div>
        {filter.trim() &&
          (q !== filter.trim() ? (
            <small>Searching…</small>
          ) : (
            (list.status ??
            (list.items.length ? (
              <>
                <FilteredTree rows={list.items} q={q} projectId={projectId} />
                {list.more && (
                  <button className="more" onClick={() => go('/search', false, q)}>
                    Show all results
                  </button>
                )}
              </>
            ) : (
              <small>No matching titles</small>
            )))
          ))}
      </div>
      <div className="quick">
        <button aria-current={route.type === 'recent' ? 'page' : undefined} onClick={() => go('/recent')}>
          <Clock3 />
          Recent
        </button>
        <button aria-current={route.type === 'drafts' ? 'page' : undefined} onClick={() => go('/drafts')}>
          <FilePenLine />
          Drafts
        </button>
        {session.multi_user && (
          <button aria-current={route.type === 'shared' ? 'page' : undefined} onClick={() => go('/shared')}>
            <UsersRound />
            Shared with me
          </button>
        )}
        <button aria-current={route.type === 'trash' ? 'page' : undefined} onClick={() => go('/trash')}>
          <Trash2 />
          Trash
        </button>
      </div>
    </>
  )
}

type FilterNode = Pick<Item, 'id' | 'title'> & {
  kind: Item['kind'] | 'project'
  children: Map<string, FilterNode>
}

// Reconstruct just the visible paths the server returned. Inserting a nested
// match never requires fetching a hidden parent or opening the original tree.
function FilteredTree({ rows, q, projectId }: { rows: Item[]; q: string; projectId?: string }) {
  const { go, selected } = useApp()
  const root = new Map<string, FilterNode>()
  for (const row of rows) {
    let siblings = root
    for (const part of [...row.path, row]) {
      if (part.id === projectId) continue
      let node = siblings.get(part.id)
      if (!node) {
        node = { id: part.id, title: part.title, kind: part.kind, children: new Map() }
        siblings.set(node.id, node)
      }
      siblings = node.children
    }
  }
  function render(siblings: Map<string, FilterNode>): ReactNode {
    return Array.from(siblings.values()).map((node) => (
      <div key={node.id} className="branch">
        <button
          className="tree-hit"
          aria-current={node.id === selected?.id ? 'page' : undefined}
          onClick={() => go(href(node))}
        >
          {node.kind === 'page' ? <FileText /> : <Folder />}
          <span>
            <Highlight title={node.title} q={q} />
          </span>
        </button>
        {!!node.children.size && <div className="nested">{render(node.children)}</div>}
      </div>
    ))
  }
  return render(root)
}

type TreeProps = {
  projectId?: string
  parentId?: string
  selectedId?: string
  expanded: Set<string>
  toggle: (id: string) => void
}
function Tree(props: TreeProps) {
  const { change } = useApp()
  const list = useList<Item>(
    query(
      '/items',
      props.parentId
        ? { parent_id: props.parentId }
        : props.projectId
          ? { project_id: props.projectId }
          : { shared: true },
    ),
    change,
  )
  return (
    <>
      {list.status ?? list.items.map((item) => <Branch key={item.id} {...props} item={item} />)}
      {list.more}
    </>
  )
}

function Branch({ item, ...props }: TreeProps & { item: Item }) {
  const { go, open } = useApp()
  const isFolder = item.kind === 'folder'
  const expanded = props.expanded.has(item.id)
  const drop = useDrop(isFolder ? destination(item) : undefined)
  return (
    <div className="branch">
      <div className="row" {...drop} {...drag(item)}>
        {isFolder ? (
          <IconButton
            label={(expanded ? 'Collapse ' : 'Expand ') + item.title}
            aria-expanded={expanded}
            onClick={() => props.toggle(item.id)}
          >
            <ChevronRight className={expanded ? 'rotated' : ''} />
          </IconButton>
        ) : (
          <span className="tree-indent" />
        )}
        <button
          className="tree-node grow"
          aria-current={props.selectedId === item.id ? 'page' : undefined}
          onClick={() => go(href(item))}
        >
          {isFolder ? <Folder /> : <FileText />}
          <span className="clip">{item.title}</span>
        </button>
        <IconButton
          className="tree-menu icon"
          label={'Options for ' + item.title}
          onClick={() => open({ type: 'actions', item })}
        >
          <Ellipsis />
        </IconButton>
      </div>
      {expanded && isFolder && (
        <div className="nested">
          <Tree {...props} parentId={item.id} />
        </div>
      )}
    </div>
  )
}
