import { lazy, Suspense, useCallback, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import {
  CircleUserRound,
  Ellipsis,
  FilePenLine,
  History,
  LogOut,
  Maximize,
  Menu,
  PanelLeft,
  PanelLeftOpen,
  Pin,
  PinOff,
  Search,
  Settings,
  Share2,
  X,
} from 'lucide-react'
import { get, query, signOut, type Session } from './api'
import {
  can,
  Context,
  href,
  parsePath,
  type Container,
  type Item,
  type Modal,
  type Project,
  type Segment,
} from './model'
import { Busy, Dialog, ErrorNotice, HelpLink, IconButton, ShellLayout, useAction, useList, useRead } from './ui'
import { Collection, Explorer, SearchResults, Sidebar, Trash, useDrop, type SearchState } from '../library/Library'
import { Manage } from '../library/Manage'
import { Frame } from '../viewer/Frame'
import './shell.css'

const Account = lazy(() => import('../access/Account'))
const Admin = lazy(() => import('../access/Admin'))
const Editor = lazy(() => import('../review/Editor'))
const Drafts = lazy(() => import('../review/Review').then((m) => ({ default: m.Drafts })))
const ReviewScreen = lazy(() => import('../review/Review').then((m) => ({ default: m.ReviewScreen })))

const titles: Record<string, string> = {
  drafts: 'Drafts',
  review: 'Review',
  search: 'Search',
  recent: 'Recent',
  trash: 'Trash',
  shared: 'Shared with me',
  account: 'Account',
  admin: 'Settings',
  new: 'New page',
  editor: 'Edit source',
}

function Crumb({
  segment,
  go,
  project,
}: {
  segment: Segment
  go: (url: string) => void
  project: Project | null
}) {
  const drop = useDrop({
    parent_id: segment.kind === 'folder' ? segment.id : null,
    project_id: project?.id ?? null,
    title: segment.title,
  })
  return (
    <button className="crumb" aria-label={segment.title} {...drop} onClick={() => go(href(segment))}>
      {segment.title}
    </button>
  )
}
function getPreference() {
  try {
    return localStorage.getItem('pages:pinned') !== 'false'
  } catch {
    return true
  }
}
export default function Shell({ session, accept }: { session: Session; accept: (user: Session | null) => void }) {
  const [route, setRoute] = useState(() => {
    // Back and Forward can return to an entry from a previous sign-in.
    if (history.state?.actor !== session.user_id) history.replaceState({ actor: session.user_id }, '')
    return parsePath()
  })
  const [generation, bump] = useState(0)
  const [toast, message] = useState('')
  const [pinned, pin] = useState(getPreference)
  const [wide, resize] = useState(() => window.matchMedia('(min-width:850px)').matches)
  const [revealed, reveal] = useState(false)
  const [focused, focus] = useState(false)
  const [modal, open] = useState<Modal | null>(null)
  const [menu, showMenu] = useState(false)
  const [live, setLive] = useState<number | null>(null)
  const pane = useRef<HTMLElement>(null)
  const dirty = useRef(false)
  const logoutAction = useAction()
  const pinnedNow = pinned && wide
  const shown = !focused && (pinnedNow || revealed)
  const projects = useList<Project>('/projects?limit=100', generation)
  const active = route.type === 'home' ? session.project_id : route.type === 'projects' ? route.id : null
  const listing = useList<Item, Container>(
    active
      ? query('/items', { project_id: active })
      : route.type === 'folders'
        ? query('/items', { parent_id: route.id })
        : null,
    generation,
  )
  const background =
    route.type === 'search' ? (history.state?.viewer as ReturnType<typeof parsePath> | undefined) : undefined
  const viewer = route.type === 'p' ? route : background
  const pagePath = viewer ? '/pages/' + viewer.id : null
  const page = useRead<Item>(pagePath, generation, true)
  const drafts = useList<{ submission_id: string }>(
    can(page.data, 'review') ? query('/drafts', { status: 'pending', page_id: viewer?.id, limit: 1 }) : null,
    generation,
  )
  const selected = page.data ?? listing.data?.folder ?? null
  const home = projects.items.find((p) => p.id === session.project_id) ?? null
  const projectId = selected?.project_id ?? active ?? route.project
  const current =
    listing.data?.project ??
    projects.items.find((p) => p.id === projectId) ??
    (selected || route.type === 'shared' ? null : home)
  const path = selected?.path ?? []
  const title = selected?.title ?? (active ? current?.name : titles[route.type]) ?? 'Pages'
  const searchOrigin = useRef<SearchState>({ text: '', kind: 'all', scope: 'library', body: false })
  function refresh(text?: string) {
    bump((n) => n + 1)
    if (text) message(text)
  }
  const mayLeave = () => !dirty.current || window.confirm('Discard unsaved changes?')
  const reset = useCallback(() => {
    reveal(false)
    showMenu(false)
    focus(false)
    open(null)
    if (history.state?.actor !== session.user_id) history.replaceState({ actor: session.user_id }, '')
    const next = parsePath()
    const nextViewer = next.type === 'p' ? next : history.state?.viewer
    if (nextViewer?.url !== viewer?.url) setLive(null)
    setRoute(next)
  }, [session.user_id, viewer?.url])
  function go(url: string, replace = false, titleFilter = '') {
    if (!mayLeave()) return
    if (url === '/search')
      searchOrigin.current = {
        text: titleFilter,
        kind: 'all',
        scope: titleFilter && current ? 'project' : 'library',
        body: false,
        project: current?.id,
        folder: selected?.kind === 'folder' ? selected.id : (selected?.parent_id ?? undefined),
      }
    const target = document.activeElement?.closest<HTMLElement>('[data-selected]')?.dataset.selected
    const scroller = background ? document.querySelector('dialog[open]') : pane.current
    history.replaceState(
      { ...history.state, actor: session.user_id, scroll: scroller?.scrollTop ?? 0, selection: target },
      '',
    )
    if (replace || route.url === url) history.replaceState({}, '', url)
    else
      history.pushState(
        url === '/search'
          ? { actor: session.user_id, viewer, search: searchOrigin.current }
          : { actor: session.user_id },
        '',
        url,
      )
    dirty.current = false
    reset()
    // Changing routes already fetches the new destination fresh from the
    // server; only bump generation when reloading the same URL or returning
    // home so navigating between folders does not refetch /projects every click.
    if (route.url === url || url === '/') refresh()
  }
  async function logout() {
    if (!mayLeave()) return
    await signOut()
    accept(null)
    history.replaceState(null, '', '/')
  }
  useEffect(() => {
    const media = window.matchMedia('(min-width:850px)')
    const update = () => resize(media.matches)
    const pop = () => {
      if (!mayLeave()) {
        history.pushState({}, '', route.url)
        return
      }
      dirty.current = false
      reset()
      bump((n) => n + 1)
    }
    const key = (event: KeyboardEvent) => {
      if (document.querySelector('dialog[open]')) return
      if (event.key === 'Escape') {
        reveal(false)
        focus(false)
      }
    }
    const before = (event: BeforeUnloadEvent) => {
      if (dirty.current) event.preventDefault()
    }
    window.addEventListener('popstate', pop)
    window.addEventListener('beforeunload', before)
    window.addEventListener('keydown', key)
    media.addEventListener('change', update)
    return () => {
      window.removeEventListener('popstate', pop)
      window.removeEventListener('beforeunload', before)
      window.removeEventListener('keydown', key)
      media.removeEventListener('change', update)
    }
  }, [reset, route.url])
  useEffect(() => {
    document.title = title + ' · Pages'
  }, [title])
  useEffect(() => {
    if (!pagePath) return
    const check = () => {
      if (!document.hidden) bump((n) => n + 1)
    }
    const timer = setInterval(check, 45000)
    window.addEventListener('focus', check)
    return () => {
      clearInterval(timer)
      window.removeEventListener('focus', check)
    }
  }, [pagePath])
  useLayoutEffect(() => {
    const main = (background ? document.querySelector<HTMLElement>('dialog') : null) ?? pane.current!
    const { scroll, selection } = history.state ?? {}
    main.scrollTop = scroll ?? 0
    if (!(selection || scroll)) return
    const restore = () => {
      main.scrollTop = scroll ?? 0
      const button =
        selection && main.querySelector<HTMLElement>('[data-selected="' + CSS.escape(selection) + '"]')
      if (button) {
        button.focus({ preventScroll: true })
        observer.disconnect()
      }
    }
    const observer = new MutationObserver(restore)
    observer.observe(main, { subtree: true, childList: true })
    const timer = setTimeout(() => observer.disconnect(), 1800)
    return () => {
      clearTimeout(timer)
      observer.disconnect()
    }
  }, [route])
  function togglePin() {
    try {
      localStorage.setItem('pages:pinned', String(!pinned))
    } catch {
      /* preference for this tab only */
    }
    reveal(false)
    pin(!pinned)
  }
  const pageVisible = Boolean(viewer)
  const treeSegments = listing.data?.path ?? page.data?.path ?? []
  const navButton = (
    <button
      className="library"
      aria-label="Library"
      onClick={() => (pinnedNow ? togglePin() : reveal(!revealed))}
      aria-expanded={shown}
      aria-controls="library"
    >
      <PanelLeft />
      <span>Library</span>
    </button>
  )
  let view: ReactNode
  switch (route.type) {
    case 'home':
    case 'projects':
    case 'folders':
      view =
        route.type === 'home' && !session.project_id ? (
          <p className="sheet">
            Your personal project is suspended. Contact your administrator to restore access.
          </p>
        ) : (
          (listing.status ??
          (listing.data && (
            <Explorer
              items={listing.items}
              project={listing.data.project}
              folder={listing.data.folder}
              more={listing.more}
            />
          )))
        )
      break
    case 'recent':
    case 'shared':
      view = <Collection shared={route.type === 'shared'} />
      break
    case 'search':
      if (!background) {
        view = <SearchResults initial={history.state?.search ?? searchOrigin.current} />
        break
      }
      // An open reader remains mounted while search is displayed over it.
      view = null
      break
    case 'new':
    case 'editor':
      view = <Editor />
      break
    case 'account':
      view = <Account />
      break
    case 'admin':
      view = session.administrator ? <Admin /> : <ErrorNotice error="Administrator access required." />
      break
    case 'drafts':
      view = <Drafts />
      break
    case 'review':
      view = <ReviewScreen />
      break
    case 'trash':
      view = <Trash />
      break
    case 'p':
      break
    default:
      view = (
        <div className="sheet">
          <h1>Page unavailable</h1>
          <button onClick={() => go('/')}>Open My pages</button>
        </div>
      )
  }
  if (viewer) {
    view =
      page.status ??
      (page.data && (
        <>
          {!!page.error && (
            <div className="row version-banner" role="status">
              Checking for updates failed. <button onClick={page.retry}>Check again</button>
            </div>
          )}
          {viewer.revision ? (
            <div className="row version-banner">
              <span className="grow">Viewing revision {viewer.revision}</span>
              <button onClick={() => go(href(page.data!))}>Back to current</button>
            </div>
          ) : null}
          {!viewer.revision && page.data.live_withdrawn ? (
            <div className="sheet">
              <h1>Page withdrawn</h1>
              <p>
                The current revision is unavailable. Publish a replacement or restore an available revision from
                history.
              </p>
            </div>
          ) : (
            <Frame
              key={viewer.url}
              head={viewer.revision ? null : page.data.live_no}
              onGrant={(grant) => setLive(grant.revision)}
              target={viewer.revision ? { page_id: viewer.id, revision: viewer.revision } : { page_id: viewer.id }}
            />
          )}
        </>
      ))
  }
  return (
    <Context.Provider
      value={{
        session,
        route,
        go,
        change: generation,
        dirty,
        projects: projects.items,
        current,
        selected,
        open,
        refresh,
        message,
        updateSession: async () => accept(await get<Session>('/session')),
        logout,
        closeNav: () => reveal(false),
      }}
    >
      <ShellLayout toast={toast} message={message}>
        <div className="toolbar" hidden={focused}>
          {navButton}
          <span className="divider" />
          <nav className="crumbs grow" aria-label="Breadcrumb">
            {selected && !path.length && session.multi_user && (
              <button className="crumb" onClick={() => go('/shared')}>
                Shared with me
              </button>
            )}
            {path.map((segment) => (
              <Crumb key={segment.id} segment={segment} go={go} project={current} />
            ))}
            {!!(path.length || (selected && session.multi_user)) && <span className="slash">/</span>}
            <strong className="clip" aria-current="page">
              {title}
            </strong>
          </nav>
          <IconButton label="Search" onClick={() => go('/search')}>
            <Search />
          </IconButton>
          {page.data && (
            <>
              {drafts.items[0] && (
                <button className="tag pending" onClick={() => go('/review/' + drafts.items[0]!.submission_id)}>
                  Review
                </button>
              )}
              {can(page.data, 'history') && (
                <button
                  aria-label="Revision history"
                  title="Revision history"
                  disabled={page.refreshing}
                  onClick={() => open({ type: 'history', item: page.data! })}
                >
                  <History />v{route.revision ?? live ?? page.data.live_no}
                </button>
              )}
              {can(page.data, 'share') && (session.multi_user || session.public_links) && (
                <IconButton
                  label="Share"
                  disabled={page.refreshing}
                  className="icon touch-hide"
                  onClick={() => open({ type: 'share', item: page.data! })}
                >
                  <Share2 />
                </IconButton>
              )}
              <IconButton
                label="Page actions"
                disabled={page.refreshing}
                onClick={() => open({ type: 'actions', item: page.data! })}
              >
                <Ellipsis />
              </IconButton>
              <IconButton label="Focus mode" onClick={() => focus(true)}>
                <Maximize />
              </IconButton>
            </>
          )}
          <IconButton label="Management menu" onClick={() => showMenu(true)}>
            <Menu />
          </IconButton>
        </div>
        {focused && (
          <IconButton className="icon handle" label="Show navigation" onClick={() => focus(false)}>
            <PanelLeftOpen />
          </IconButton>
        )}
        <div className="workspace">
          {!pinnedNow && !focused && !revealed && (
            <button
              className="edge"
              aria-label="Reveal library"
              onPointerEnter={(e) => {
                if (e.pointerType === 'mouse') reveal(true)
              }}
              onClick={() => reveal(true)}
            />
          )}
          {!pinnedNow && shown && (
            <button className="scrim" aria-label="Dismiss library" onClick={() => reveal(false)} />
          )}
          <aside id="library" aria-label="Library" hidden={!shown} className={pinnedNow ? 'pinned' : 'overlay'}>
            <div className="nav-head row">
              <button className="grow" onClick={() => go(current ? '/projects/' + current.id : '/')}>
                {current?.name ?? 'Library'}
              </button>
              {wide && (
                <IconButton label={pinnedNow ? 'Unpin sidebar' : 'Pin sidebar'} onClick={togglePin}>
                  {pinnedNow ? <PinOff /> : <Pin />}
                </IconButton>
              )}
              {!pinnedNow && (
                <IconButton label="Close library" onClick={() => reveal(false)}>
                  <X />
                </IconButton>
              )}
            </div>
            {(current || session.multi_user) && <Sidebar segments={treeSegments} shown={shown} />}
            {projects.error ? projects.status : null}
            {projects.more}
          </aside>
          <main key={viewer?.url ?? route.url} ref={pane} className={pageVisible ? 'viewer' : 'scroll'}>
            <Suspense fallback={<Busy />}>{view}</Suspense>
          </main>
        </div>
        {background && (
          <Dialog large title="Search the library" close={() => history.back()}>
            <SearchResults initial={history.state?.search ?? searchOrigin.current} />
          </Dialog>
        )}
        {modal && <Manage key={modal.type} modal={modal} />}
        {menu && (
          <Dialog title="Pages" close={() => showMenu(false)}>
            <div className="options stack">
              <button onClick={() => go('/')}>
                <PanelLeft />
                My pages
              </button>
              <button onClick={() => go('/drafts')}>
                <FilePenLine />
                Drafts
              </button>
              <button onClick={() => go('/account')}>
                <CircleUserRound />
                Account and tokens
              </button>
              {session.administrator && (
                <button onClick={() => go('/admin')}>
                  <Settings />
                  Settings
                </button>
              )}
              <HelpLink article="start" />
              <button onClick={() => logoutAction.run(logout)}>
                <LogOut />
                Sign out · {session.display_name}
              </button>
              <ErrorNotice error={logoutAction.error} />
            </div>
          </Dialog>
        )}
      </ShellLayout>
    </Context.Provider>
  )
}
