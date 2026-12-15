import { test, expect, type Page } from '@playwright/test'
import { preview, type PreviewServer } from 'vite'
import { createHash } from 'node:crypto'
import { install } from './shell'

let server: PreviewServer, origin: string
test.beforeAll(async () => {
  server = await preview({ configFile: false, preview: { host: '127.0.0.1', port: 0 }, logLevel: 'error' })
  const address = server.httpServer.address()
  if (!address || typeof address === 'string') throw new Error('Preview requires a local port')
  origin = 'http://127.0.0.1:' + address.port
})
test.afterAll(async () => {
  await server.close()
})

test('focus refresh keeps a live app during outages and removes it after a denial', async ({ page }) => {
  const data = await install(page)
  await page.goto(origin + '/p/guide')
  const note = page.frameLocator('iframe').getByLabel('Notes')
  await note.fill('Retained')
  let status = 503
  await page.route('**/api/v1/pages/guide', (route) =>
    route.fulfill({ status, json: { error: { code: 'failure', message: 'Refresh failed' } } }),
  )
  await page.evaluate(() => window.dispatchEvent(new Event('focus')))
  await expect(page.getByText('Checking for updates failed.', { exact: false })).toBeVisible()
  await expect(note).toHaveValue('Retained')
  status = 404
  await page.evaluate(() => window.dispatchEvent(new Event('focus')))
  await expect(page.locator('iframe')).toHaveCount(0)
  await expect(page.getByRole('alert')).toContainText('Refresh failed')
  data.verify()
})

test('temporary ticket renewal outage is retried before the original deadline', async ({ page }) => {
  await page.clock.install()
  const data = await install(page)
  let renewals = 0
  await page.route('**/api/v1/views/renew', (route) => {
    renewals++
    return route.fulfill(
      renewals === 1
        ? { status: 503, json: { error: { code: 'busy', message: 'Busy' } } }
        : { status: 403, json: { error: { code: 'denied', message: 'Revoked' } } },
    )
  })
  await page.goto(origin + '/p/guide')
  const note = page.frameLocator('iframe').getByLabel('Notes')
  await note.fill('Retained')
  await page.clock.fastForward(640000)
  await expect.poll(() => renewals).toEqual(1)
  await expect(note).toHaveValue('Retained')
  await page.clock.fastForward(3000)
  await expect(page.locator('iframe')).toHaveCount(0)
  expect(renewals).toEqual(2)
  data.verify()
})

test('scope selection never sends a scope name in place of an ID', async ({ page }) => {
  const data = await install(page)
  await page.goto(origin + '/p/guide')
  await page.getByLabel('Search', { exact: true }).click()
  const dialog = page.getByRole('dialog')
  await dialog.getByRole('searchbox').fill('Webb')
  const scope = dialog.getByLabel('Search in')
  for (const value of ['project', 'folder', 'library', 'project']) {
    const response = page.waitForRequest(
      (r) => r.url().includes('/api/v1/search?') && new URL(r.url()).searchParams.get('scope') === value,
    )
    await scope.selectOption(value)
    const query = new URL((await response).url()).searchParams
    expect(query.get('project_id')).toBe(value === 'project' ? 'project' : null)
    expect(query.get('folder_id')).toBe(value === 'folder' ? 'folder' : null)
  }
  data.verify()
})

test('mobile search announces one dismissible copy notice inside the active dialog', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 600 })
  await page.context().grantPermissions(['clipboard-write'])
  const data = await install(page)
  await page.goto(origin + '/p/guide')
  const search = page.getByRole('button', { name: 'Search', exact: true })
  await search.click()
  const dialog = page.getByRole('dialog')
  await dialog.getByRole('searchbox').fill('Webb')
  const copy = dialog.getByRole('button', { name: 'Copy search link' })
  await copy.click()
  const text = 'Search link copied'
  const status = dialog.getByRole('status').filter({ hasText: text })
  await expect(status).toBeInViewport({ ratio: 1 })
  await expect(page.getByText(text, { exact: true })).toHaveCount(1)
  const dismiss = status.getByRole('button')
  await dismiss.focus()
  await expect(dismiss).toBeFocused()
  await dismiss.click()
  await expect(page.getByText(text, { exact: true })).toHaveCount(0)
  await expect(copy).toBeFocused()
  await copy.click()
  await expect(status).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(dialog).toHaveCount(0)
  await expect(search).toBeFocused()
  await page.getByRole('status').filter({ hasText: text }).click()
  await expect(page.getByText(text, { exact: true })).toHaveCount(0)
  data.verify()
})

test('a late search response cannot replace results from the next debounced query', async ({ page }) => {
  const data = await install(page)
  // Let the old transport finish even after cancellation. This exercises the
  // stale-result guard independently of the browser's ability to stop a fetch.
  await page.addInitScript(() => {
    const request = window.fetch.bind(window)
    window.fetch = async (input, init) => {
      if (typeof input !== 'string' || new URL(input, location.origin).searchParams.get('q') !== 'lunar')
        return request(input, init)
      const response = await request(input, { ...init, signal: undefined })
      const parse = response.json.bind(response)
      response.json = async () => {
        const result = await parse()
        document.documentElement.dataset.lateSearch = init?.signal?.aborted ? 'cancelled' : 'active'
        return result
      }
      return response
    }
  })
  let release!: () => void
  const held = new Promise<void>((resolve) => {
    release = resolve
  })
  const queries: string[] = []
  await page.route('**/api/v1/search?*', async (route) => {
    const params = new URL(route.request().url()).searchParams
    const q = params.get('q')!
    queries.push(q)
    expect(params.get('include_text')).toBe('true')
    if (q === 'lunar') await held
    const item = {
      id: q,
      kind: 'page',
      path: [],
      active_version: 1,
      role: 'viewer',
      allowed_actions: ['view'],
      title: q === 'lunar' ? 'Moon log' : 'Sun log',
      match_reason: 'body',
      excerpt: q + ' observations',
      changed_at: '2026-12-15T09:42:00Z',
    }
    await route.fulfill({ json: { items: [item], next_cursor: q === 'lunar' ? 'obsolete' : null } })
  })
  await page.goto(origin + '/search')
  const main = page.getByRole('main')
  const field = main.getByRole('searchbox')
  const rows = main.locator('.item-link')
  await main.getByLabel('Include page text').check()
  await field.fill('lunar')
  // Both requests must actually cross the debounce boundary.
  await expect.poll(() => queries).toEqual(['lunar'])
  await field.fill('solar')
  await expect(rows).toContainText(['solar observations'])
  expect(queries).toEqual(['lunar', 'solar'])
  release()
  await expect(page.locator('html')).toHaveAttribute('data-late-search', 'cancelled')
  await page.evaluate(
    () => new Promise<void>((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve()))),
  )
  await expect(field).toHaveValue('solar')
  await expect(rows).toHaveCount(1)
  await expect(rows).toContainText('Sun log')
  await expect(rows).toContainText('solar observations')
  await expect(main.getByRole('button', { name: 'Show more' })).toHaveCount(0)
  data.verify()
})

test('a version shows signed lines and explicitly loads full inert source only on demand', async ({ page }) => {
  const data = await install(page)
  const source = '<script>document.title="Unexpected"</script>\n' + 'x'.repeat(8300) + '\nEnd of version'
  const sha256 = createHash('sha256').update(source).digest('hex')
  let reads = 0
  await page.route('**/api/v1/submissions/saved/version', (route) =>
    route.fulfill({
      json: {
        title: 'A draft',
        author: 'Ada',
        status: 'saved',
        base_version: 2,
        active_version: 2,
        submission_id: 'saved',
        version_no: 3,
        page_id: 'guide',
        files: [
          {
            path: 'index.html',
            media_type: 'text/html',
            size: source.length,
            sha256,
            change: 'changed',
            old_text: 'A line removed',
            new_text: source.slice(0, 8192),
            truncated: true,
          },
        ],
      },
    }),
  )
  await page.route('**/api/v1/submissions/saved/files?*', (route) => {
    reads++
    const params = new URL(route.request().url()).searchParams
    expect(params.get('path')).toBe('index.html')
    return route.fulfill({ json: { offset: 0, next_offset: null, data_base64: btoa(source), sha256 } })
  })
  await page.goto(origin + '/versions/saved')
  await page.locator('summary').click()
  await expect(page.getByText(/This comparison is truncated/)).toBeVisible()
  await expect(page.locator('.diff .minus')).toContainText('− A line removed')
  await expect(page.locator('.diff .plus').first()).toContainText('+ <script>')
  expect(reads).toBe(0)
  await page.getByRole('button', { name: 'Read full version file' }).click()
  await expect(page.getByLabel('Full version file')).toContainText('End of version')
  await expect(page).not.toHaveTitle('Unexpected')
  expect(reads).toBe(1)
  data.verify()
})

test('discarded inactive page uses owner trash confirmation and its current version', async ({ page }) => {
  const data = await install(page)
  await page.route('**/api/v1/submissions/discarded/version', (route) =>
    route.fulfill({
      json: {
        page_id: 'guide',
        project_id: 'project',
        status: 'discarded',
        version_no: 1,
        title: 'Never active',
        active_version: null,
        base_version: null,
        expected_version: 17,
        can_trash: true,
        author: 'Ada',
      },
    }),
  )
  await page.goto(origin + '/versions/discarded')
  await page.getByRole('button', { name: 'Move to Trash' }).click()
  await page.getByRole('button', { name: 'Review changes' }).click()
  await page.getByRole('dialog').getByRole('button', { name: 'Move to Trash' }).click()
  await expect(page).toHaveURL(origin + '/drafts')
  expect(data.requests.find((r) => r.path.endsWith('/trash'))?.body).toMatchObject({
    expected_version: 17,
    confirmation: 'exact',
  })
  data.verify()
})

test('a withdrawn head offers activating an older version and never reads the blocked source', async ({
  page,
}) => {
  const data = await install(page)
  await page.route('**/api/v1/pages/guide', (route) =>
    route.fulfill({
      json: {
        id: 'guide',
        kind: 'page',
        title: 'Example',
        active_version: 2,
        live_withdrawn: true,
        project_id: 'project',
        path: [],
        allowed_actions: ['history', 'activate', 'submit'],
      },
    }),
  )
  await page.route('**/api/v1/pages/guide/versions*', (route) =>
    route.fulfill({
      json: {
        items: [
          { version_no: 2, withdrawn: true, status: 'active', submission_id: 'two', active_version: 2 },
          { version_no: 1, withdrawn: false, status: 'previous', submission_id: 'one', active_version: 2 },
        ],
        next_cursor: null,
      },
    }),
  )
  await page.goto(origin + '/p/guide')
  await expect(page.getByRole('heading', { name: 'Page withdrawn' })).toBeVisible()
  await page.getByLabel('Version history').click()
  await expect(page.getByRole('button', { name: 'Activate', exact: true })).toBeVisible()
  await expect(page.getByRole('button', { name: 'Compare' })).toHaveCount(0)
  expect(data.requests.some((r) => r.path === '/views' || r.path.endsWith('/files'))).toBe(false)
  data.verify()
})

test('settings show impact and prompt for fresh sign-in on a sensitive write', async ({ page }) => {
  const data = await install(page, { apiTokens: true })
  await page.route('**/api/v1/admin/settings', (route) =>
    route.request().method() === 'GET'
      ? route.fallback()
      : route.fulfill({ status: 403, json: { error: { code: 'reauthenticate', message: 'Sign in again.' } } }),
  )
  await page.goto(origin + '/admin')
  await page.getByLabel('Allow API tokens').uncheck()
  await expect(page.getByText(/Block 3 active API tokens/)).toBeVisible()
  page.once('dialog', (dialog) => dialog.accept())
  await page.getByRole('button', { name: 'Save site settings' }).click()
  await expect(page.getByRole('button', { name: 'Sign in again' })).toBeVisible()
  data.verify()
})

test('page operations wait for refreshed version metadata', async ({ page }) => {
  const data = await install(page)
  await page.goto(origin + '/p/guide')
  const actions = page.getByLabel('Page actions')
  await expect(actions).toBeEnabled()
  let release!: () => void
  const pending = new Promise<void>((resolve) => {
    release = resolve
  })
  await page.route('**/api/v1/pages/guide', async (route) => {
    await pending
    await route.fulfill({
      json: {
        id: 'guide',
        kind: 'page',
        title: 'Updated',
        project_id: 'project',
        version: 12,
        active_version: 3,
        path: [],
        allowed_actions: ['view', 'trash'],
      },
    })
  })
  await page.evaluate(() => window.dispatchEvent(new Event('focus')))
  await expect(actions).toBeDisabled()
  release()
  await actions.click()
  await page.getByRole('button', { name: 'Move to Trash' }).click()
  await page.getByRole('button', { name: 'Review changes' }).click()
  await expect(page.getByText(/3 versions/)).toBeVisible()
  expect(data.requests.find((r) => r.path.endsWith('/trash-preview'))?.body).toMatchObject({
    expected_version: 12,
  })
  data.verify()
})

test('the hidden sidebar preserves its expansion without loading folders in the background', async ({ page }) => {
  const data = await install(page)
  await page.goto(origin + '/')
  await page.getByLabel('Expand Field guides').click()
  const sidebar = page.getByRole('complementary')
  await expect(sidebar.getByText('Through Webb’s eyes')).toBeVisible()
  await page.getByLabel('Unpin sidebar').click()
  await expect(sidebar).toBeHidden()
  const before = data.requests.filter((r) => r.path === '/items').length
  await page.getByRole('main').getByText('Field guides').click()
  await expect(page.getByRole('heading', { name: 'Field guides' })).toBeVisible()
  expect(data.requests.filter((r) => r.path === '/items')).toHaveLength(before + 1)
  await page.getByRole('button', { name: 'Library', exact: true }).click()
  await expect(sidebar.getByText('Through Webb’s eyes')).toBeVisible()
  data.verify()
})

test('Find ignores case and Undo and Redo follow text changes in the selected file', async ({ page }) => {
  const data = await install(page)
  await page.goto(origin + '/new')
  const text = page.getByLabel('File contents')
  await expect(text).toHaveValue(/My page/)
  const starter = await text.inputValue()
  await text.fill('Alpha [sky] SKY [SkY]')
  const find = page.getByLabel('Find text')
  await find.fill('[SKY]')
  await find.press('Enter')
  const selected = () =>
    text.evaluate((el: HTMLTextAreaElement) => el.value.slice(el.selectionStart, el.selectionEnd))
  expect(await selected()).toBe('[sky]')
  await page.getByRole('button', { name: 'Find next' }).click()
  expect(await selected()).toBe('[SkY]')
  await page.getByLabel('New file').click()
  await page.getByLabel('Relative path').fill('a.js')
  await page.getByRole('button', { name: 'Add file', exact: true }).click()
  await expect(page.getByLabel('Undo')).toBeDisabled()
  await text.fill('console.log("Hello")')
  await page.getByRole('button', { name: /index.html/ }).click()
  await page.getByLabel('Undo').click()
  await expect(text).toHaveValue(starter)
  await page.getByRole('button', { name: /a.js/ }).click()
  await expect(text).toHaveValue('console.log("Hello")')
  await text.press('Control+z')
  await expect(text).toHaveValue('')
  await text.press('Control+Shift+z')
  await expect(text).toHaveValue('console.log("Hello")')
  await page.getByRole('button', { name: /index.html/ }).click()
  await page.getByLabel('Redo').click()
  await expect(text).toHaveValue('Alpha [sky] SKY [SkY]')
  await page.getByLabel('Undo').click()
  await text.fill('Different')
  await expect(page.getByLabel('Redo')).toBeDisabled()
  data.verify()
})

test('binary previews choose the canonical MIME type by extension', async ({ page }) => {
  const data = await install(page)
  await page.goto(origin + '/new')
  for (const [name, type] of [
    ['star.JPG', 'image/jpeg'],
    ['star.jpeg', 'image/jpeg'],
    ['star.ico', 'image/x-icon'],
  ] as const) {
    await page
      .locator('input[type=file][aria-label="Add files"]')
      .setInputFiles({ name, mimeType: 'application/octet-stream', buffer: Buffer.from([1, 2, 3, 4]) })
    const preview = page.getByAltText(name)
    await expect(preview).toHaveAttribute('src', /^blob:/)
    const mime = await preview.evaluate(async (element: HTMLImageElement) =>
      (await fetch(element.src)).headers.get('Content-Type'),
    )
    expect(mime).toBe(type)
  }
  data.verify()
})

test('show all results carries the project title query, keyboard selection and a shareable filter', async ({
  page,
  context,
}) => {
  const data = await install(page)
  await context.grantPermissions(['clipboard-read', 'clipboard-write'], { origin })
  await page.route('**/api/v1/search?*', (route) =>
    route.fulfill({
      json: {
        items: [
          { id: 'guide', title: 'Through Webb’s eyes', kind: 'page', path: [], allowed_actions: ['view'] },
          { id: 'other', title: 'Another Webb page', kind: 'page', path: [], allowed_actions: ['view'] },
        ],
        next_cursor: 'next',
      },
    }),
  )
  await page.goto(origin + '/')
  await expect(page.getByRole('heading', { name: 'My pages' })).toBeVisible()
  await page.getByLabel('Filter titles').fill('Webb')
  await page.getByRole('button', { name: 'Show all results' }).click()
  const main = page.getByRole('main')
  const query = main.getByRole('searchbox')
  await expect(query).toHaveValue('Webb')
  await expect(main.getByLabel('Search in')).toHaveValue('project')
  await main.getByLabel('Type').selectOption('page')
  await main.getByLabel('Include page text').check()
  await main.getByLabel('Copy search link').click()
  const address = new URL(await page.evaluate(() => navigator.clipboard.readText()))
  expect(address.pathname).toEqual('/search')
  expect(address.search).toEqual('')
  expect(Object.fromEntries(new URLSearchParams(address.hash.slice(1)))).toEqual({
    q: 'Webb',
    scope: 'project',
    id: 'project',
    kind: 'page',
    include_text: 'true',
  })
  await page.goto(origin + '/')
  await page.goto(address.href)
  await expect(main.getByLabel('Search in')).toHaveValue('project')
  await expect(main.getByLabel('Type')).toHaveValue('page')
  await expect(main.getByLabel('Include page text')).toBeChecked()
  await expect(page).toHaveURL(origin + '/search')
  const first = main.locator('[data-selected="guide"]')
  const second = main.locator('[data-selected="other"]')
  await expect(first).toBeVisible()
  await query.press('ArrowDown')
  await expect(first).toBeFocused()
  await page.keyboard.press('ArrowDown')
  await expect(second).toBeFocused()
  await page.keyboard.press('ArrowUp')
  await expect(first).toBeFocused()
  await page.keyboard.press('Enter')
  await expect(page.locator('iframe')).toBeVisible()
  await page.goBack()
  await expect(query).toHaveValue('Webb')
  await expect(first).toBeFocused()
  data.verify()
})

test('saving a stale working draft compares all three sources and keeps choices after a load failure', async ({
  page,
}) => {
  const data = await install(page)
  const saved = {
    'index.html': 'original before typing',
    'only-mine.csv': 'Carry,forward',
    'gone.txt': 'Removed on live',
  }
  const latest = { 'index.html': 'Latest release', 'added.txt': 'Added in another session' }
  const old = { 'index.html': 'Base release', 'gone.txt': 'Removed on live' }
  const info = (path: string, value: string) => ({
    path,
    sha256: createHash('sha256').update(value).digest('hex'),
    size: value.length,
    media_type: 'text/plain',
  })
  const manifest = (contents: Record<string, string>) =>
    Object.entries(contents).map(([path, value]) => info(path, value))
  const draft = {
    submission_id: 'private',
    page_id: 'guide',
    title: 'Example',
    can_edit: true,
    status: 'working',
    warnings: [],
    manifest_hash: 'old',
    base_version: 2,
    base_activation: 2,
  }
  await page.route('**/api/v1/editor/drafts/private', (route) =>
    route.fulfill({ json: { ...draft, files: manifest(saved) } }),
  )
  let broken = true
  const readFile = async (route: import('@playwright/test').Route, contents: Record<string, string>) => {
    const path = new URL(route.request().url()).searchParams.get('path')
    if (!path) return route.fulfill({ json: { files: manifest(contents) } })
    const value = contents[path]!
    if (path === 'only-mine.csv' && broken) {
      broken = false
      return route.fulfill({
        status: 503,
        json: { error: { code: 'unavailable', message: 'Could not read the file.' } },
      })
    }
    return route.fulfill({
      json: { ...info(path, value), data_base64: btoa(value), offset: 0, next_offset: null },
    })
  }
  await page.route('**/api/v1/editor/drafts/private/files?*', (route) => readFile(route, saved))
  await page.route('**/api/v1/pages/guide/files?*', (route) =>
    readFile(route, new URL(route.request().url()).searchParams.get('version_no') === '2' ? old : latest),
  )
  const writes: Record<string, unknown>[] = []
  await page.route('**/api/v1/editor/drafts', (route) => {
    writes.push(route.request().postDataJSON())
    return writes.length === 1
      ? route.fulfill({ status: 409, json: { error: { code: 'active_version_conflict', message: 'Changed' } } })
      : route.fulfill({ json: { ...draft, submission_id: 'fresh', base_version: 3 } })
  })
  await page.goto(origin + '/p/guide/edit?draft=private')
  const text = page.getByLabel('File contents')
  await expect(text).toHaveValue(saved['index.html'])
  const mine = '<script>document.title="This must stay inert"</script>'
  await text.fill(mine)
  // The original save reads all files. Simulate an outage only after the conflict.
  broken = false
  await page.getByRole('button', { name: 'Save draft' }).click()
  const dialog = page.getByRole('dialog', { name: 'The active version changed' })
  await expect(dialog).toBeVisible()
  broken = true
  const indexRow = dialog.getByRole('group', { name: 'index.html' })
  for (const [side, body] of [
    ['Base v2', 'Base release'],
    ['Mine', mine],
    ['Active v3', 'Latest release'],
  ] as const) {
    await indexRow.getByRole('button', { name: 'Read full ' + side + ' · index.html' }).click()
    await expect(indexRow.getByLabel('Full ' + side + ' · index.html')).toHaveText(body)
  }
  await expect(page).not.toHaveTitle('This must stay inert')
  await indexRow.getByLabel('Keep mine').check()
  await dialog.getByRole('group', { name: 'only-mine.csv' }).getByLabel('Keep mine').check()
  await dialog.getByRole('group', { name: 'gone.txt' }).getByLabel('Use active · remove file').check()
  const commit = dialog.getByRole('button', { name: 'Save fresh draft' })
  await expect(commit).toBeDisabled()
  await dialog.getByRole('group', { name: 'added.txt' }).getByLabel('Keep active').check()
  await commit.click()
  await expect(dialog.getByRole('alert')).toContainText('Could not read the file.')
  expect(writes).toHaveLength(1)
  await expect(commit).toBeEnabled()
  await commit.click()
  await expect(page).toHaveURL(origin + '/p/guide/edit?draft=fresh')
  expect(writes[1]).toMatchObject({
    page_id: 'guide',
    expected_active_version: 3,
    expected_activation: 5,
    replaces_submission_id: 'private',
    files: [
      { path: 'added.txt', data_base64: btoa(latest['added.txt']) },
      { path: 'index.html', data_base64: btoa(mine) },
      { path: 'only-mine.csv', data_base64: btoa(saved['only-mine.csv']) },
    ],
  })
  await expect(text).toHaveValue(mine)
  data.verify()
})

test('failed route chunk keeps the shell mounted and offers recovery controls', async ({ page }) => {
  const data = await install(page)
  await page.goto(origin + '/')
  await expect(page.getByRole('heading', { name: 'My pages' })).toBeVisible()
  let failChunk = true
  let blocked = 0
  await page.route('**/assets/*.js', (route) => {
    if (failChunk) {
      blocked++
      return route.fulfill({ status: 404, body: 'missing chunk' })
    }
    return route.continue()
  })
  await page.getByLabel('Management menu').click()
  await page.getByRole('button', { name: 'Account and tokens' }).click()
  await expect(page.getByRole('heading', { name: 'View unavailable' })).toBeVisible()
  await expect(page.getByRole('alert')).toContainText('Pages could not load this screen')
  await expect(page.getByRole('button', { name: 'Reload page' })).toBeVisible()
  await expect(page.getByRole('button', { name: 'Library', exact: true })).toBeVisible()
  await expect(page.getByRole('button', { name: 'Search', exact: true })).toBeVisible()
  expect(blocked).toBeGreaterThan(0)
  // Navigating back to an already-loaded route continues working while the shell stays mounted.
  await page.getByRole('complementary').getByRole('button', { name: 'My pages', exact: true }).click()
  await expect(page.getByRole('heading', { name: 'My pages' })).toBeVisible()
  await page.getByLabel('Management menu').click()
  await page.getByRole('button', { name: 'Account and tokens' }).click()
  await expect(page.getByRole('heading', { name: 'View unavailable' })).toBeVisible()
  failChunk = false
  await page.getByRole('button', { name: 'Reload page' }).click()
  await expect(page.getByRole('heading', { name: 'Account' })).toBeVisible()
  data.verify()
})

test('distinct URLs sharing a data key revalidate without refetching projects', async ({ page }) => {
  const data = await install(page)
  await page.goto(origin + '/')
  await expect(page.getByRole('heading', { name: 'My pages' })).toBeVisible()
  const itemsBefore = data.requests.filter((r) => r.path === '/items').length
  const projectsBefore = data.requests.filter((r) => r.path === '/projects').length
  await page.getByRole('complementary').getByRole('button', { name: 'My pages', exact: true }).click()
  await expect(page).toHaveURL(origin + '/projects/project')
  await expect.poll(() => data.requests.filter((r) => r.path === '/items').length).toBeGreaterThan(itemsBefore)
  expect(data.requests.filter((r) => r.path === '/projects').length).toBe(projectsBefore)

  await page.route('**/api/v1/pages/guide/versions*', (route) =>
    route.fulfill({
      json: {
        items: [
          { version_no: 3, withdrawn: false },
          { version_no: 2, withdrawn: false },
        ],
        next_cursor: null,
      },
    }),
  )
  await page.goto(origin + '/p/guide/history/2')
  await expect(page.getByText('Viewing version 2')).toBeVisible()
  const pageReadsBefore = data.requests.filter((r) => r.path === '/pages/guide').length
  await page.getByRole('button', { name: 'Back to current' }).click()
  await expect(page).toHaveURL(origin + '/p/guide')
  await expect
    .poll(() => data.requests.filter((r) => r.path === '/pages/guide').length)
    .toBeGreaterThan(pageReadsBefore)
  data.verify()
})

test('revocation clears stale sidebar items and focus refreshes library routes', async ({ page }) => {
  const data = await install(page)
  let added = false
  await page.goto(origin + '/')
  const sidebar = page.getByRole('complementary')
  await page.getByLabel('Expand Field guides').click()
  await expect(sidebar.getByText('Through Webb’s eyes')).toBeVisible()

  await page.route('**/api/v1/items*', (route) => {
    const params = new URL(route.request().url()).searchParams
    if (params.get('parent_id') === 'folder') {
      return route.fulfill({ status: 404, json: { error: { code: 'not_found', message: 'Folder unavailable' } } })
    }
    if (params.get('project_id') === 'project') {
      const items = added
        ? [
            {
              id: 'comet',
              kind: 'page',
              title: 'Comet log',
              project_id: 'project',
              parent_id: null,
              path: [{ id: 'project', kind: 'project', title: 'My pages' }],
              active_version: 1,
              role: 'owner',
              version: 1,
              changed_at: '2026-12-15T09:42:00Z',
              allowed_actions: ['view'],
            },
          ]
        : []
      return route.fulfill({
        json: {
          items,
          next_cursor: null,
          project: {
            id: 'project',
            kind: 'personal',
            name: 'My pages',
            role: 'owner',
            allowed_actions: ['browse', 'create_folder', 'create_page'],
          },
          folder: null,
          path: [{ id: 'project', kind: 'project', title: 'My pages' }],
        },
      })
    }
    return route.fallback()
  })
  await sidebar.getByRole('button', { name: 'Field guides', exact: true }).click()
  await expect(page.getByRole('main').getByRole('alert')).toContainText('Folder unavailable')
  await expect(sidebar.getByText('Field guides')).toHaveCount(0)
  await expect(sidebar.getByText('Through Webb’s eyes')).toHaveCount(0)

  await page.getByRole('complementary').getByRole('button', { name: 'My pages', exact: true }).click()
  await expect(page).toHaveURL(origin + '/projects/project')
  added = true
  await page.evaluate(() => window.dispatchEvent(new Event('focus')))
  await expect(page.getByRole('main').getByText('Comet log')).toBeVisible()
  await expect(sidebar.getByText('Comet log')).toBeVisible()
  data.verify()
})

test('focus refreshes standalone search results and sidebar after revocation', async ({ page }) => {
  const data = await install(page)
  let revoked = false
  await page.route('**/api/v1/search?*', (route) =>
    route.fulfill({
      json: {
        items: revoked
          ? []
          : [
              {
                id: 'guide',
                kind: 'page',
                title: 'Through Webb’s eyes',
                project_id: 'project',
                parent_id: 'folder',
                path: [{ id: 'project', kind: 'project', title: 'My pages' }],
                active_version: 3,
                role: 'viewer',
                changed_at: '2026-12-15T09:42:00Z',
                allowed_actions: ['view'],
              },
            ],
        next_cursor: null,
      },
    }),
  )
  await page.route('**/api/v1/items*', (route) => {
    const params = new URL(route.request().url()).searchParams
    if (revoked && params.get('project_id') === 'project') {
      return route.fulfill({
        json: {
          items: [],
          next_cursor: null,
          project: {
            id: 'project',
            kind: 'personal',
            name: 'My pages',
            role: 'owner',
            allowed_actions: ['browse', 'create_folder', 'create_page'],
          },
          folder: null,
          path: [{ id: 'project', kind: 'project', title: 'My pages' }],
        },
      })
    }
    return route.fallback()
  })
  await page.goto(origin + '/')
  const sidebar = page.getByRole('complementary')
  await expect(sidebar.getByText('Field guides')).toBeVisible()
  await page.getByRole('button', { name: 'Search', exact: true }).click()
  await expect(page).toHaveURL(origin + '/search')
  const main = page.getByRole('main')
  await main.getByRole('searchbox').fill('Webb')
  await expect(main.getByText('Through Webb’s eyes')).toBeVisible()
  revoked = true
  await page.evaluate(() => window.dispatchEvent(new Event('focus')))
  await expect(main.getByText('Through Webb’s eyes')).toHaveCount(0)
  await expect(sidebar.getByText('Field guides')).toHaveCount(0)
  data.verify()
})

async function manageNorth(page: Page, stale = false) {
  const data = await install(page, { team: true })
  const project = {
    id: 'north',
    kind: 'shared',
    name: 'North',
    role: 'owner',
    owner_id: 'ada',
    access_version: 2,
    allowed_actions: ['manage_members'],
  }
  const grants = [
    { principal_id: 'ada', display_name: 'Ada', kind: 'user', role: 'owner', disabled: false },
    { principal_id: 'bea', display_name: 'Bea', kind: 'user', role: 'editor', disabled: false },
    { principal_id: 'group', display_name: 'Space club', kind: 'group', role: 'viewer', disabled: false },
  ]
  if (stale) grants.push({ principal_id: 'dan', display_name: 'Dan', kind: 'user', role: 'owner', disabled: true })
  const writes: Record<string, unknown>[] = []
  const previews: unknown[] = []
  let version = 2
  await page.route('**/api/v1/items?project_id=north', (r) =>
    r.fulfill({ json: { items: [], next_cursor: null, project, folder: null, path: [] } }),
  )
  await page.route('**/api/v1/projects/north/members', (r) => {
    if (r.request().method() === 'PUT') {
      writes.push(r.request().postDataJSON())
      if (stale && version === 2) {
        version++
        return r.fulfill({
          status: 409,
          json: { error: { code: 'preview_stale', message: 'The preview changed or expired.' } },
        })
      }
    }
    return r.fulfill({ json: { access_version: version, grants, inherited: [] } })
  })
  await page.route('**/api/v1/projects/north/members-preview', (r) => {
    expect(r.request().method()).toBe('POST')
    expect(r.request().headers()['x-csrf-token']).toBe('fixture')
    const change = r.request().postDataJSON()
    previews.push(change)
    function owners(entries: { principal_id: string; role: string }[]) {
      return entries
        .filter((e) => e.role === 'owner')
        .map(({ principal_id: id }) => {
          const { display_name, disabled } = grants.find((g) => g.principal_id === id)!
          return { id, display_name, disabled }
        })
    }
    return r.fulfill({
      json: {
        project_id: 'north',
        name: 'North',
        access_version: version,
        tree_version: 9,
        owners_before: owners(grants),
        owners_after: owners(change.grants),
        remaining_role: stale ? null : 'editor',
        pages: 12,
        folders: 5,
        project_members: 3,
        item_grants: 8,
        active_links: 4,
        confirmation: 'confirmed-' + previews.length,
      },
    })
  })
  await page.setViewportSize({ width: 380, height: 610 })
  await page.goto(origin + '/projects/north')
  await page.getByRole('main').getByRole('button', { name: 'Members' }).click()
  const dialog = page.getByRole('dialog')
  const save = dialog.getByRole('button', { name: 'Save access' })
  return { data, dialog, save, previews, writes }
}

test('owner changes guard the last owner and confirm the previewed handover once', async ({ page }) => {
  const { data, dialog, save, previews, writes } = await manageNorth(page)
  await expect(dialog.getByLabel('Role for Space club').locator('option')).toHaveText(['Viewer', 'Editor'])
  await dialog.getByLabel('Role for Ada').selectOption('editor')
  await expect(dialog.getByRole('alert')).toContainText('at least one active owner')
  await expect(save).toBeDisabled()
  await dialog.getByLabel('Role for Bea').selectOption('owner')
  const change = {
    access_version: 2,
    grants: [
      { principal_id: 'ada', role: 'editor' },
      { principal_id: 'bea', role: 'owner' },
      { principal_id: 'group', role: 'viewer' },
    ],
  }
  await save.click()
  await expect(dialog.getByRole('heading', { name: 'Change project owners?' })).toBeFocused()
  await expect(dialog.locator('.owners-before')).toContainText('Ada (you)')
  await expect(dialog.locator('.owners-after')).toContainText('Bea')
  await expect(dialog.locator('.owner-impact')).toContainText('Pages · 12 Folders · 5')
  await expect(dialog.locator('.owner-impact')).toContainText(
    'Project members · 3 Direct grants · 8 Active links · 4',
  )
  await expect(dialog.locator('.owner-role')).toHaveText('Your project role after saving · Editor')
  await expect(dialog).toContainText('You will lose owner access')
  expect(await dialog.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true)
  expect(previews).toEqual([change])
  expect(writes).toEqual([])
  await dialog.getByRole('button', { name: 'Back' }).click()
  await save.click()
  await dialog.getByRole('button', { name: 'Save owner changes' }).click()
  await expect(page).toHaveURL(origin + '/')
  expect(previews).toEqual([change, change])
  expect(writes).toEqual([{ operation_id: expect.any(String), ...change, confirmation: 'confirmed-2' }])
  data.verify()
})

test('stale owner confirmations require reloading before any further membership change', async ({ page }) => {
  const { data, dialog, save, previews, writes } = await manageNorth(page, true)
  await dialog.getByRole('button', { name: 'Remove Ada' }).click()
  await expect(save).toBeDisabled()
  await dialog.getByLabel('Role for Bea').selectOption('owner')
  await save.click()
  await expect(dialog.locator('.owners-after')).toContainText('Disabled')
  await expect(dialog.locator('.owner-role')).toContainText('No project access')
  await expect(dialog).toContainText('Individual grants and links')
  const commit = dialog.getByRole('button', { name: 'Save owner changes' })
  await commit.click()
  await expect(dialog.getByRole('alert')).toContainText('preview changed')
  await expect(commit).toBeDisabled()
  await dialog.getByRole('button', { name: 'Reload members' }).click()
  await expect(dialog.getByLabel('Role for Ada')).toHaveValue('owner')
  await expect(dialog.getByLabel('Role for Bea')).toHaveValue('editor')
  await expect(save).toBeDisabled()
  await dialog.getByLabel('Role for Bea').selectOption('viewer')
  await save.click()
  await expect(dialog).toHaveCount(0)
  expect(previews).toHaveLength(1)
  expect(writes).toHaveLength(2)
  expect(writes[0]).toMatchObject({ confirmation: 'confirmed-1', access_version: 2 })
  expect(writes[1]).toMatchObject({ access_version: 3 })
  expect(writes[1]).not.toHaveProperty('confirmation')
  data.verify()
})

test('recovery shows all suspended owners and sends the original project preconditions', async ({ page }) => {
  const data = await install(page, { team: true })
  const owners = [
    { id: 'ada', display_name: 'Ada', disabled: true },
    { id: 'dan', display_name: 'Dan', disabled: true },
  ]
  const guards = { project_id: 'north', owner_id: 'ada', owner_version: 2, access_version: 3, tree_version: 9 }
  const writes: unknown[] = []
  await page.route('**/api/v1/admin/recoveries', (r) => {
    if (r.request().method() === 'GET')
      return r.fulfill({ json: { items: [{ ...guards, owners, name: 'North', shared: true }] } })
    writes.push(r.request().postDataJSON())
    return r.fulfill({
      json: {
        id: 'receipt',
        expires_at: '2026-12-15T22:10:11Z',
        impact: { pages: 3, folders: 2, publications: 4, memberships: 4, item_grants: 2, active_links: 1 },
      },
    })
  })
  await page.route('**/api/v1/principals?**', (r) =>
    r.fulfill({
      json: { items: [...owners, { id: 'bea', display_name: 'Bea' }].map((u) => ({ ...u, kind: 'user' })) },
    }),
  )
  await page.goto(origin + '/admin/recovery')
  await expect(page.getByText('Ada · ada')).toBeVisible()
  await expect(page.getByText('Dan · dan')).toBeVisible()
  await page.getByRole('button', { name: 'Request recovery' }).click()
  const dialog = page.getByRole('dialog')
  await expect(dialog).toContainText('Ada (ada), Dan (dan)')
  await dialog.getByRole('searchbox').fill('Bea')
  await expect(dialog.locator('.results button')).toHaveCount(1)
  await dialog.getByRole('button', { name: /Bea/ }).click()
  await dialog.getByLabel('Reason').fill('Both owners have left')
  await dialog.getByRole('button', { name: 'Request recovery' }).click()
  await expect(dialog).toContainText('North · Ada, Dan → Bea')
  expect(writes).toEqual([
    {
      ...guards,
      operation_id: expect.any(String),
      kind: 'reassign',
      new_owner_id: 'bea',
      reason: 'Both owners have left',
    },
  ])
  data.verify()
})

test('direct grants cannot make someone a project owner', async ({ page }) => {
  const data = await install(page, { team: true })
  await page.route('**/api/v1/items/guide/grants', (r) =>
    r.fulfill({
      json: {
        access_version: 2,
        inherited: [],
        grants: [{ principal_id: 'bea', display_name: 'Bea', kind: 'user', role: 'editor', disabled: false }],
      },
    }),
  )
  await page.goto(origin + '/p/guide')
  await page.getByRole('button', { name: 'Share', exact: true }).click()
  await expect(page.getByLabel('Role for Bea').locator('option')).toHaveText(['Viewer', 'Editor'])
  data.verify()
})
