import { createContext, useContext, type RefObject } from 'react'
import type { Session } from './api'

export type Role = 'viewer' | 'contributor' | 'manager' | 'owner'
export type Segment = { kind: 'project' | 'folder'; id: string; title: string }
export type Project = {
  id: string
  name: string
  kind: 'personal' | 'shared'
  role: Role
  owner_id: string
  tree_version: number
  access_version: number
  allowed_actions: string[]
}
export type Item = {
  id: string
  kind: 'page' | 'folder'
  title: string
  version: number
  project_id: string | null
  parent_id: string | null
  live_no: number | null
  role: Role
  path: Segment[]
  changed_at: string
  allowed_actions: string[]
  live_withdrawn?: boolean
  match_reason?: string
  excerpt?: string | null
}
export type Container = { project: Project | null; folder: Item | null; path: Segment[] }
export type Batch = Pick<Item, 'title' | 'id' | 'kind' | 'parent_id'> & {
  batch_id: string
  project_id: string
  count: number
  trashed_at: string
}
export type Destination = { project_id: string | null; parent_id: string | null; title: string }
export type TrashItem = Pick<Item, 'id' | 'project_id' | 'title' | 'version'>
export type Modal =
  | { type: 'actions' | 'rename' | 'access' | 'share' | 'history'; item: Item }
  | { type: 'trash'; item: TrashItem }
  | { type: 'move'; item: Item; destination?: Destination }
  | { type: 'folder'; destination: Destination }
  | { type: 'restore'; batch: Batch }
  | { type: 'project' | 'empty'; project: Project }

export type Path = {
  url: string
  id: string
  type: string
  revision: number | undefined
  source?: string
  parent?: string
  project?: string
}
export function parsePath(): Path {
  const [, type, id, detail, revision] = location.pathname.split('/')
  const params = new URLSearchParams(location.search)
  // Keep resource identifiers opaque and confined to a single path segment.
  const fields = [id, params.get('draft'), params.get('folder'), params.get('project')]
  const valid =
    fields.every((field) => field == null || /^[a-zA-Z0-9_-]+$/.test(field)) &&
    (!['p', 'projects', 'folders', 'review'].includes(type ?? '') || !!id) &&
    (!detail ||
      (type === 'p' &&
        (detail === 'edit' ||
          (detail === 'history' &&
            !!revision &&
            /^[1-9][0-9]*$/.test(revision) &&
            Number.isSafeInteger(Number(revision))))))
  return {
    type: !valid ? 'unavailable' : type === 'p' && detail === 'edit' ? 'editor' : type || 'home',
    url: location.pathname + location.search,
    id: id ?? '',
    revision: detail === 'history' ? Number(revision) : undefined,
    source: params.get('draft') ?? undefined,
    parent: params.get('folder') ?? undefined,
    project: params.get('project') ?? undefined,
  }
}
export function href(item: { kind: Item['kind'] | 'project'; id: string }) {
  return (item.kind === 'page' ? '/p/' : item.kind === 'folder' ? '/folders/' : '/projects/') + item.id
}
export const destination = (folder: Item): Destination => ({
  project_id: folder.project_id,
  parent_id: folder.id,
  title: folder.title,
})
export const can = (resource: Item | Project | null | undefined, action: string) =>
  Boolean(resource?.allowed_actions.includes(action))
export type Workspace = {
  session: Session
  route: Path
  change: number
  dirty: RefObject<boolean>
  projects: Project[]
  current: Project | null
  selected: Item | null
  go: (path: string, replace?: boolean, titleFilter?: string) => void
  refresh: (message?: string) => void
  updateSession: () => Promise<void>
  logout: () => Promise<void>
  message: (text: string) => void
  open: (modal: Modal | null) => void
  closeNav: () => void
}
export const Context = createContext<Workspace | null>(null)
export function useApp() {
  const value = useContext(Context)
  if (!value) throw new Error('Workspace context required.')
  return value
}
