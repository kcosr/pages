import { type Page, expect } from '@playwright/test'

const root = {
  id: 'project',
  kind: 'personal',
  name: 'My pages',
  role: 'owner',
  allowed_actions: ['browse', 'create_folder', 'create_page'],
}
const stamp = '2026-12-15T09:42:00Z'
const profile = {
  display_name: 'Ada',
  user_id: 'ada',
  administrator: true,
  multi_user: false,
  csrf_token: 'fixture',
  project_id: root.id,
  public_links: false,
  index_text: true,
  allow_empty_trash: false,
  allow_api_tokens: false,
  local_login: 'ada',
}
const item = { role: 'owner', version: 1, changed_at: stamp, project_id: root.id, parent_id: null }
const rootPath = [{ id: root.id, kind: 'project', title: root.name }]
const folder = {
  ...item,
  id: 'folder',
  kind: 'folder',
  title: 'Field guides',
  path: rootPath,
  active_version: null,
  allowed_actions: ['browse', 'create_page', 'create_folder', 'rename', 'move', 'trash'],
}
const path = [...rootPath, { id: folder.id, kind: folder.kind, title: folder.title }]
const publication = {
  ...item,
  id: 'guide',
  kind: 'page',
  title: 'Through Webb’s eyes',
  path,
  parent_id: folder.id,
  active_version: 3,
  activation_no: 5,
  allowed_actions: ['view', 'history', 'submit', 'activate', 'rename', 'move', 'trash', 'withdraw', 'share'],
}
const draft = {
  title: publication.title,
  page_id: publication.id,
  submission_id: 'working',
  status: 'working',
  base_version: 3,
  base_activation: 5,
  activation_no: 5,
  version_no: null,
  agent: false,
  active_version: 3,
  author: 'Ada',
  credential: 'Editor',
  warnings: [],
  can_edit: true,
  manifest_hash: 'hash',
  submitted_at: stamp,
}
const choices = { ...publication, id: 'planner', title: 'Build planner', parent_id: null, path: rootPath }
const metadata = { id: 'stars', title: 'A sky chart', parent_id: null, path: rootPath }
const all = [
  folder,
  choices,
  { ...publication, ...metadata },
  { ...choices, id: 'survey', title: 'Observing log' },
]
const empty = { items: [], next_cursor: null }
export async function install(page: Page, options: { team?: boolean; apiTokens?: boolean } = {}) {
  const requests: { path: string; body: Record<string, unknown> }[] = []
  const unexpected: string[] = []
  const errors: string[] = []
  const person = { ...profile, multi_user: !!options.team, allow_api_tokens: !!options.apiTokens }
  page.on('pageerror', (error) => errors.push(error.message))
  await page.route('**/api/v1/**', async (route) => {
    const request = route.request()
    const { pathname, searchParams } = new URL(request.url())
    const pathName = pathname.slice(7)
    const body = request.postDataJSON() ?? {}
    requests.push({ path: pathName, body })
    if (request.method() !== 'GET') expect(request.headers()['x-csrf-token']).toEqual('fixture')
    const respond = (json: unknown) => route.fulfill({ json })
    switch (pathName) {
      case '/session':
        return respond(person)
      case '/projects':
        return respond({ ...empty, items: [root] })
      case '/items': {
        if (searchParams.has('shared')) return respond({ ...empty, project: null, path: [] })
        const child = searchParams.has('parent_id')
        return respond({
          ...empty,
          project: root,
          folder: child ? folder : null,
          items: child ? [publication] : all,
          path: child ? path : rootPath,
        })
      }
      case '/pages/guide':
        return respond(publication)
      case '/drafts':
        return respond(empty)
      case '/search':
        return respond({ ...empty, items: [publication] })
      case '/admin/settings':
        return respond({
          ...person,
          access_version: 2,
          index_count: 4,
          index_total: 4,
          active_public_links: 0,
          active_api_tokens: options.apiTokens ? 3 : 0,
        })
      case '/admin/activation-policy':
        return respond({ policy_version: 1, allow_team_activation: false })
      case '/admin/groups':
        return respond({
          items: [
            {
              id: 'group',
              display_name: 'Astronomy',
              source: 'local',
              disabled: false,
              version: 1,
              member_ids: ['ada'],
              project_count: 2,
            },
          ],
        })
      case '/admin/users':
        return respond({
          items: [
            {
              id: 'ada',
              display_name: 'Ada',
              disabled: false,
              version: 1,
              local_login: 'ada',
              administrator: true,
            },
          ],
        })
      case '/admin/directory':
        return respond({
          version: 1,
          tenant_id: null,
          client_id: null,
          source: 'off',
          configured: false,
          groups: [],
          users: [],
          settings: {
            enabled: false,
            directory_enabled: false,
            jit_provisioning: true,
            external_membership_ttl: '8h',
            directory_refresh_interval: '1h',
            flow_ttl: '10m',
            max_pending_flows: 10000,
          },
        })
      case '/items/guide/grants':
        return respond({ access_version: 1, grants: [], inherited: [] })
      case '/pages/guide/links':
        return respond({ access_version: 1, items: [] })
      case '/account/tokens':
      case '/account/connections':
        return respond({ items: [] })
      case '/editor/drafts':
        return respond({ ...draft, status: 'working', title: body.title ?? draft.title })
      case '/editor/drafts/working/version':
        return respond({
          ...draft,
          version_no: 1,
          base_version: null,
          active_version: body.activate ? 1 : null,
          base_activation: 0,
          activation_no: body.activate ? 1 : 0,
          status: body.activate ? 'active' : 'saved',
        })
      case '/submissions/working/version':
        return respond({
          ...draft,
          status: 'saved',
          version_no: 1,
          active_version: null,
          base_version: null,
          base_activation: 0,
          activation_no: 0,
          can_activate: true,
          can_discard: true,
          audience: { shared: false, live_links: 0, grants: [], grant_count: 0 },
          files: [{ change: 'added', path: 'index.html', size: 16, new_text: '<h1>Example</h1>' }],
        })
      case '/pages/guide/activations':
        return respond({
          ...draft,
          status: 'active',
          version_no: body.version_no,
          active_version: body.version_no,
          activation_no: body.expected_activation + 1,
        })
      case '/views':
        return respond({
          url: 'https://render.example.test/v/fixture/index.html',
          ticket: 'fixture',
          version_no: 3,
          title: publication.title,
          expires_at: new Date(Date.now() + 900000).toISOString(),
        })
      case '/items/guide/trash-preview':
        return respond({
          confirmation: 'exact',
          count: 1,
          history_count: 3,
          draft_count: 1,
          link_count: 0,
          grant_count: 0,
          transfer: false,
          audience_changed: false,
          before: [],
          after: [],
          items: [publication],
          bytes: 24,
        })
      case '/items/guide/trash':
        return respond({ batch_id: 'batch' })
      default:
        unexpected.push(pathName)
        return route.fulfill({ status: 404, json: { error: { message: 'Unexpected test route.' } } })
    }
  })
  await page.route('https://render.example.test/**', (r) =>
    r.fulfill({
      contentType: 'text/html',
      body: '<style>body{height:1900px}</style><input aria-label="Notes" value="Ready">',
    }),
  )
  return {
    requests,
    verify() {
      expect(errors).toEqual([])
      expect(unexpected).toEqual([])
    },
  }
}
