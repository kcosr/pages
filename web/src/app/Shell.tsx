import {
  Component,
  lazy,
  Suspense,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type ComponentType,
  type LazyExoticComponent,
  type ReactNode,
} from 'react'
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
import { Failure, get, query, signOut, type Session } from './api'
import {
  can,
  Context,
  href,
  parsePath,
  type Container,
  type EditorState,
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

const failedRoutes = new Set<() => void>()
function resetFailedRoutes() {
  for (const reset of [...failedRoutes]) reset()
}
function lazyRoute(load: () => Promise<{ default: ComponentType }>) {
  let Loaded: LazyExoticComponent<ComponentType> | null = null
  const reset = () => {
    Loaded = null
    failedRoutes.delete(reset)
  }
  return function LazyRoute() {
    if (!Loaded) {
      Loaded = lazy(() =>
        load().catch((error) => {
          failedRoutes.add(reset)
          throw error
        }),
      )
    }
    return <Loaded />
  }
}

const Account = lazyRoute(() => import('../access/Account'))
const Admin = lazyRoute(() => import('../access/Admin'))
const Editor = lazyRoute(() => import('../versions/Editor'))
const Drafts = lazyRoute(() => import('../versions/Versions').then((m) => ({ default: m.Drafts })))
const VersionScreen = lazyRoute(() => import('../versions/Versions').then((m) => ({ default: m.VersionScreen })))

class RouteBoundary extends Component<{ resetKey: string; children: ReactNode }, { error: unknown }> {
  state: { error: unknown } = { error: null }

  static getDerivedStateFromError(error: unknown) {
    return { error }
  }

  componentDidCatch(error: unknown) {
    console.error(error)
  }

  componentDidUpdate(previous: { resetKey: string }) {
    if (previous.resetKey !== this.props.resetKey && this.state.error) {
      resetFailedRoutes()
      this.setState({ error: null })
    }
  }

  componentWillUnmount() {
    if (this.state.error) resetFailedRoutes()
  }

  render() {
    if (this.state.error) {
      return (
        <div className="sheet stack">
          <h1>View unavailable</h1>
          <ErrorNotice error="Pages could not load this screen. Reload the page to try again." />
          <div className="row">
            <button type="button" className="border" onClick={() => window.location.reload()}>
              Reload page
            </button>
          </div>
        </div>
      )
    }
    return <Suspense fallback={<Busy />}>{this.props.children}</Suspense>
  }
}

function routeListingPath(r: ReturnType<typeof parsePath>, personalProjectId: string | null) {
  const active = r.type === 'home' ? personalProjectId : r.type === 'projects' ? r.id : null
  return active
    ? query('/items', { project_id: active })
    : r.type === 'folders'
      ? query('/items', { parent_id: r.id })
      : null
}

function routePagePath(r: ReturnType<typeof parsePath>, background?: ReturnType<typeof parsePath>) {
  const v = r.type === 'p' ? r : background
  return v ? '/pages/' + v.id : null
}

const titles: Record<string, string> = {
  drafts: 'Drafts',
  versions: 'Version details',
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
    return { ...parsePath(), visit: 0 }
  })
  const [generation, bump] = useState(0)
  const [navGeneration, bumpNav] = useState(0)
  const [routeGeneration, bumpRoute] = useState(0)
  const [toast, message] = useState('')
  const [pinned, pin] = useState(getPreference)
  const [wide, resize] = useState(() => window.matchMedia('(min-width:850px)').matches)
  const [revealed, reveal] = useState(false)
  const [focused, focus] = useState(false)
  const [modal, open] = useState<Modal | null>(null)
  const [menu, showMenu] = useState(false)
  const [frameEpoch, reopen] = useState(0)
  const [live, setLive] = useState<number | null>(null)
  const pane = useRef<HTMLElement>(null)
  const editor = useRef<EditorState | null>(null)
  const logoutAction = useAction()
  const pinnedNow = pinned && wide
  const shown = !focused && (pinnedNow || revealed)
  const navChange = generation + navGeneration
  const routeChange = generation + routeGeneration
  const projects = useList<Project>('/projects?limit=100', navChange)
  const active = route.type === 'home' ? session.project_id : route.type === 'projects' ? route.id : null
  const listingPath = routeListingPath(route, session.project_id)
  const listing = useList<Item, Container>(listingPath, routeChange)
  const background =
    route.type === 'search' ? (history.state?.viewer as ReturnType<typeof parsePath> | undefined) : undefined
  const viewer = route.type === 'p' ? route : background
  const pagePath = routePagePath(route, background)
  const page = useRead<Item>(pagePath, routeChange, true)
  const drafts = useList<{ submission_id: string }>(
    can(page.data, 'activate') ? query('/drafts', { status: 'saved', page_id: viewer?.id, limit: 1 }) : null,
    routeChange,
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
  const mayLeave = () => !editor.current?.dirty || window.confirm('Discard unsaved changes?')
  const reset = useCallback(() => {
    // Retire the old editor synchronously, even before React commits the next route.
    editor.current = null
    reveal(false)
    showMenu(false)
    focus(false)
    open(null)
    if (history.state?.actor !== session.user_id) history.replaceState({ actor: session.user_id }, '')
    const next = parsePath()
    const nextViewer = next.type === 'p' ? next : history.state?.viewer
    if (nextViewer?.url !== viewer?.url) setLive(null)
    setRoute((previous) => ({ ...next, visit: previous.visit + 1 }))
    return next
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
    const same = (editor.current?.url ?? route.url) === url
    if (replace || same) history.replaceState({}, '', url)
    else
      history.pushState(
        url === '/search'
          ? { actor: session.user_id, viewer, search: searchOrigin.current }
          : { actor: session.user_id },
        '',
        url,
      )
    const next = reset()
    const nextListingPath = routeListingPath(next, session.project_id)
    const nextPagePath = routePagePath(next)
    // Changing routes already fetches a new destination path fresh from the
    // server. Bump full generation on reload/home, and bump destination
    // revalidation when a distinct URL resolves to the same API key (for
    // example `/` <-> `/projects/:personal` or `/p/:id` <-> `/p/:id/history/:rev`).
    if (same || url === '/') refresh()
    else if (
      (nextListingPath && nextListingPath === listingPath) ||
      (next.type === 'p' && nextPagePath && nextPagePath === pagePath)
    )
      bumpRoute((n) => n + 1)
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
        history.pushState({ actor: session.user_id }, '', editor.current?.url ?? route.url)
        return
      }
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
      if (editor.current?.dirty) event.preventDefault()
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
  }, [reset, route.url, session.user_id])
  useEffect(() => {
    document.title = title + ' · Pages'
  }, [title])
  useEffect(() => {
    const denied = [listing.error, page.error].some(
      (error) => error instanceof Failure && (error.status === 403 || error.status === 404),
    )
    if (denied) {
      bumpNav((n) => n + 1)
      open(null)
    }
  }, [listing.error, page.error])
  const liveRoute = Boolean(
    pagePath ||
    listingPath ||
    route.type === 'search' ||
    route.type === 'shared' ||
    route.type === 'recent' ||
    route.type === 'trash' ||
    route.type === 'drafts' ||
    route.type === 'versions',
  )
  useEffect(() => {
    if (!liveRoute) return
    const check = () => {
      if (!document.hidden) bump((n) => n + 1)
    }
    // Clicking out of the embedded document fires window focus between
    // pointerdown and click. A refresh at that point would disable the
    // targeted button before its click arrives. External focus still refreshes.
    let fromFrame = false
    const pointerStart = () => {
      fromFrame = document.hasFocus() && document.activeElement instanceof HTMLIFrameElement
    }
    const pointerEnd = () => {
      fromFrame = false
    }
    const refocus = () => {
      if (!fromFrame) check()
      fromFrame = false
    }
    window.addEventListener('pointerdown', pointerStart, true)
    window.addEventListener('pointerup', pointerEnd, true)
    window.addEventListener('pointercancel', pointerEnd, true)
    window.addEventListener('blur', pointerEnd)
    window.addEventListener('focus', refocus)
    const timer = pagePath ? setInterval(check, 45000) : undefined
    return () => {
      if (timer !== undefined) clearInterval(timer)
      window.removeEventListener('pointerdown', pointerStart, true)
      window.removeEventListener('pointerup', pointerEnd, true)
      window.removeEventListener('pointercancel', pointerEnd, true)
      window.removeEventListener('blur', pointerEnd)
      window.removeEventListener('focus', refocus)
    }
  }, [liveRoute, pagePath])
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
      view = <Editor key={route.visit} />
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
    case 'versions':
      view = <VersionScreen />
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
          {viewer.versionNo ? (
            <div className="row version-banner">
              <span className="grow">Viewing version {viewer.versionNo}</span>
              <button onClick={() => go(href(page.data!))}>Back to current</button>
            </div>
          ) : null}
          {!viewer.versionNo && page.data.live_withdrawn ? (
            <div className="sheet">
              <h1>Page withdrawn</h1>
              <p>
                The active version is unavailable. Activate a different version from history or save a replacement.
              </p>
            </div>
          ) : (
            <Frame
              key={viewer.url + '-' + frameEpoch}
              head={viewer.versionNo ? null : page.data.active_version}
              onGrant={(grant) => setLive(grant.version_no)}
              target={
                viewer.versionNo ? { page_id: viewer.id, version_no: viewer.versionNo } : { page_id: viewer.id }
              }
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
        change: navChange,
        editor,
        projects: projects.items,
        current,
        selected,
        open,
        refresh,
        showActive: (pageId, number, replace) => {
          go('/p/' + pageId, replace)
          setLive(number)
          reopen((n) => n + 1)
          refresh('Activated v' + number)
        },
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
                <button
                  className="tag inactive"
                  title="Open inactive version"
                  onClick={() => go('/versions/' + drafts.items[0]!.submission_id)}
                >
                  Inactive
                </button>
              )}
              {can(page.data, 'history') && (
                <button
                  aria-label="Version history"
                  title="Version history"
                  disabled={page.refreshing}
                  onClick={() => open({ type: 'history', item: page.data! })}
                >
                  <History />v{route.versionNo ?? live ?? page.data.active_version}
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
            <RouteBoundary resetKey={viewer?.url ?? route.url}>{view}</RouteBoundary>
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
