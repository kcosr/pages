import { test, expect, type Locator, type Page, type Route } from '@playwright/test'
import { createHash } from 'node:crypto'
import { preview, type PreviewServer } from 'vite'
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

const button = (scope: Page | Locator, name: string) => scope.getByRole('button', { name, exact: true })
const title = 'Through Webb’s eyes'
const time = '2026-12-15T09:42:00Z'
const operation = expect.stringMatching(/^[a-f0-9-]{36}$/)
const html = (n: number) => '<h1>Field guide ' + n + '</h1>'
function file(n: number) {
  const text = html(n)
  return {
    media_type: 'text/html',
    path: 'index.html',
    size: text.length,
    sha256: createHash('sha256').update(text).digest('hex'),
  }
}
function read(route: Route, n: number) {
  const params = new URL(route.request().url()).searchParams
  if (params.has('path'))
    return route.fulfill({ json: { ...file(n), offset: 0, next_offset: null, data_base64: btoa(html(n)) } })
  return route.fulfill({ json: { manifest_hash: 'entry-' + n, files: [file(n)] } })
}
const entry = {
  page_id: 'guide',
  title,
  author: 'Ada',
  credential: 'Pages CLI',
  agent: true,
  project_id: 'project',
  submitted_at: time,
  submission_id: 'four',
  status: 'saved',
  version_no: 4,
  activation_no: 5,
  base_activation: 5,
  base_revision: 3,
  live_revision: 3,
  can_edit: true,
  can_activate: true,
  can_discard: true,
  can_manage_policy: true,
  can_withdraw: true,
  expected_version: 17,
  manifest_hash: 'entry-4',
  warnings: [],
  message: 'Show the next nebula',
  audience: { shared: true, live_links: 1, grant_count: 1, grants: [{ name: 'Space club', role: 'viewer' }] },
  files: [{ ...file(4), change: 'changed', old_text: html(3), new_text: html(4) }],
}
const active = {
  ...entry,
  version_no: 3,
  submission_id: 'three',
  status: 'active',
  can_activate: false,
  agent: false,
}
const previous = {
  ...entry,
  version_no: 2,
  submission_id: 'two',
  status: 'previous',
  can_discard: false,
  agent: false,
}
const working = {
  ...entry,
  version_no: null,
  submission_id: 'private',
  status: 'working',
  agent: false,
  files: [file(4)],
}
const rows = [entry, active, previous].map((row) => ({ ...row, revision: row.version_no }))
const item = {
  id: 'guide',
  kind: 'page',
  role: 'owner',
  live_no: 3,
  activation_no: 5,
  version: 17,
  title,
  path: [],
  project_id: 'project',
  allowed_actions: ['view', 'history', 'submit', 'activate', 'withdraw', 'share'],
}
async function fixtures(page: Page) {
  const data = await install(page, { team: true })
  await page.route('**/api/v1/submissions/four/version', (r) => r.fulfill({ json: entry }))
  await page.route('**/api/v1/submissions/two/version', (r) => r.fulfill({ json: previous }))
  await page.route('**/api/v1/pages/guide/versions*', (r) =>
    r.fulfill({ json: { items: rows, next_cursor: null } }),
  )
  await page.route('**/api/v1/pages/guide/files?*', (r) =>
    read(r, Number(new URL(r.request().url()).searchParams.get('revision'))),
  )
  await page.route('**/api/v1/submissions/four/files*', (r) => read(r, 4))
  await page.route('**/api/v1/editor/drafts/working/files?*', (r) => read(r, 4))
  await page.route('**/api/v1/editor/drafts/private', (r) => r.fulfill({ json: working }))
  await page.route('**/api/v1/editor/drafts/private/files?*', (r) => read(r, 4))
  await page.route('**/api/v1/drafts*', (r) => {
    const status = new URL(r.request().url()).searchParams.get('status')
    return r.fulfill({
      json: { items: [entry, working].filter((row) => row.status === status), next_cursor: null },
    })
  })
  return data
}
async function fits(locator: Locator) {
  expect(await locator.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1)
}

test('Save and activate saves privately first, supports cancellation and sends one atomic command', async ({
  page,
}) => {
  const data = await install(page)
  await page.setViewportSize({ width: 320, height: 600 })
  await page.goto(origin + '/new')
  await page.getByLabel('Page title').fill('Example')
  await page.getByLabel('File contents').fill(html(1))
  await fits(page.getByRole('main'))
  const save = button(page, 'Save and activate')
  await save.click()
  const dialog = page.getByRole('dialog')
  await expect(dialog).toContainText('readers with access')
  await button(dialog, 'Cancel').click()
  await expect(page).toHaveURL(origin + '/p/guide/edit?draft=working')
  expect(data.requests.filter((r) => r.path === '/editor/drafts')).toHaveLength(1)
  expect(data.requests.some((r) => r.path.endsWith('/version') || r.path.endsWith('/activations'))).toBe(false)
  await save.click()
  await button(dialog, 'Save and activate').click()
  await expect(page).toHaveURL(origin + '/p/guide')
  await expect(page.locator('iframe')).toBeVisible()
  expect(data.requests.filter((r) => r.path === '/editor/drafts')).toHaveLength(1)
  expect(data.requests.filter((r) => r.path.endsWith('/version') || r.path.endsWith('/activations'))).toEqual([
    {
      path: '/editor/drafts/working/version',
      body: { operation_id: operation, manifest_hash: 'hash', activate: true },
    },
  ])
  data.verify()
})

test('drafts separate human working files from inactive agent versions, with private preview and edit a copy', async ({
  page,
}) => {
  const data = await fixtures(page)
  await page.setViewportSize({ width: 360, height: 640 })
  await page.goto(origin + '/drafts')
  const row = page.locator('.draft-row')
  await expect(row).toHaveCount(1)
  await expect(row).toContainText('Agent · Pages CLI')
  await fits(page.getByRole('main'))
  await button(page, 'My drafts').click()
  await expect(row).toContainText('Person')
  await row.click()
  await expect(page).toHaveURL(origin + '/p/guide/edit?draft=private')
  await expect(page.getByLabel('File contents')).toHaveValue(html(4))
  await button(page, 'Preview').click()
  await expect(page.locator('dialog iframe')).toBeVisible()
  await page.keyboard.press('Escape')
  await page.goBack()
  await expect(page.locator('.draft-row')).toContainText('Agent · Pages CLI')
  await row.click()
  await expect(page).toHaveURL(origin + '/versions/four')
  await expect(page.locator('.version-audience')).toContainText('Space club')
  await expect(page.locator('iframe')).toHaveCount(0)
  await fits(page.getByRole('main'))
  await button(page, 'Preview').click()
  await expect(page.locator('dialog iframe')).toBeVisible()
  await page.keyboard.press('Escape')
  expect(data.requests.filter((r) => r.path === '/views').map((r) => r.body)).toEqual([
    { submission_id: 'private' },
    { submission_id: 'four' },
  ])
  await button(page, 'Edit a copy').click()
  await expect(page.getByLabel('File contents')).toHaveValue(html(4))
  await expect(page.getByRole('status').filter({ hasText: 'Unsaved changes' })).toBeVisible()
  await button(page, 'Save draft').click()
  await expect(page).toHaveURL(origin + '/p/guide/edit?draft=working')
  expect(data.requests.find((r) => r.path === '/editor/drafts')?.body).toEqual({
    operation_id: operation,
    page_id: 'guide',
    expected_revision: 3,
    expected_activation: 5,
    files: [{ path: 'index.html', data_base64: btoa(html(4)) }],
  })
  expect(data.requests.some((r) => r.path.endsWith('/activations'))).toBe(false)
  data.verify()
})

test('history shows all versions, changes, events and rollback reuses the existing number and reloads the reader', async ({
  page,
}) => {
  const data = await fixtures(page)
  await page.route('**/api/v1/pages/guide/activations*', (r) => {
    if (r.request().method() === 'POST') return r.fallback()
    return r.fulfill({
      json: {
        items: [
          {
            version_no: 2,
            activation_no: 4,
            actor: 'Bea',
            credential: 'Pages CLI',
            agent: true,
            activated_at: time,
          },
        ],
        next_cursor: null,
      },
    })
  })
  await page.goto(origin + '/p/guide')
  const old = page.frameLocator('iframe').getByLabel('Notes')
  await old.fill('Existing input')
  await button(page, 'Version history').click()
  const dialog = page.getByRole('dialog')
  const entries = dialog.locator('.version-row')
  await expect(entries.locator('.tag')).toHaveText(['Inactive', 'Active', 'Previously active'])
  await expect(entries.first().getByRole('button', { name: 'Withdraw' })).toHaveCount(0)
  await expect(entries.nth(1).getByRole('button', { name: 'Activate' })).toHaveCount(0)
  await button(dialog, 'Activation timeline').click()
  await expect(dialog).toContainText('Activated v2')
  await expect(dialog).toContainText('Bea · Agent · Pages CLI')
  await button(dialog, 'Versions').click()
  await button(entries.first(), 'Compare').click()
  await expect(dialog).toContainText('Changes from v3 to v4')
  await button(dialog, 'changed · index.html').click()
  await expect(dialog.locator('.diff .plus')).toContainText(html(4))
  await expect(dialog.locator('.diff .minus')).toContainText(html(3))
  await button(dialog, 'Back to history').click()
  await button(entries.last(), 'Activate').click()
  await expect(dialog).toContainText('v2 in place of v3')
  expect(data.requests.some((r) => r.path.endsWith('/activations'))).toBe(false)
  await button(dialog, 'Activate v2').click()
  await expect(dialog).toHaveCount(0)
  await expect.poll(() => data.requests.filter((r) => r.path === '/views').length).toBe(2)
  await expect(old).toHaveValue('Ready')
  expect(data.requests.find((r) => r.path.endsWith('/activations'))?.body).toEqual({
    operation_id: operation,
    version_no: 2,
    expected_activation: 5,
  })
  expect(data.requests.some((r) => r.path.endsWith('/version') || r.path === '/editor/drafts')).toBe(false)
  data.verify()
})

test('stale activation stops until the person reads current details and confirms with a new activation counter', async ({
  page,
}) => {
  const data = await fixtures(page)
  const counters: number[] = []
  await page.route('**/api/v1/submissions/four/version', (r) =>
    r.fulfill({ json: { ...entry, activation_no: counters.length === 0 ? 5 : 7 } }),
  )
  await page.route('**/api/v1/pages/guide/activations', (r) => {
    counters.push(r.request().postDataJSON().expected_activation)
    if (counters.length === 1)
      return r.fulfill({
        status: 409,
        json: { error: { code: 'activation_conflict', message: 'Active version changed twice.' } },
      })
    return r.fulfill({ json: { ...entry, status: 'active', live_revision: 4, activation_no: 8 } })
  })
  await page.goto(origin + '/versions/four')
  await button(page, 'Activate').click()
  await button(page, 'Activate v4').click()
  await expect(page.getByRole('alert')).toContainText('changed twice')
  await expect(button(page, 'Activate v4')).toBeDisabled()
  await button(page, 'Try again').click()
  await button(page, 'Activate').click()
  await expect(page.getByRole('dialog')).toContainText('changed since this version was prepared')
  expect(counters).toEqual([5])
  await button(page, 'Activate v4').click()
  await expect(page).toHaveURL(origin + '/p/guide')
  expect(counters).toEqual([5, 7])
  data.verify()
})

test('a rollback prompts readers without resetting state until they choose to reload', async ({ page }) => {
  const data = await fixtures(page)
  await page.goto(origin + '/p/guide')
  const note = page.frameLocator('iframe').getByLabel('Notes')
  await note.fill('My work')
  await page.route('**/api/v1/pages/guide', (r) => r.fulfill({ json: { ...item, live_no: 2, activation_no: 6 } }))
  await page.evaluate(() => window.dispatchEvent(new Event('focus')))
  await expect(page.getByText('The active version changed.')).toBeVisible()
  await expect(note).toHaveValue('My work')
  expect(data.requests.filter((r) => r.path === '/views')).toHaveLength(1)
  await button(page, 'Reload').click()
  await expect(note).toHaveValue('Ready')
  data.verify()
})

test('activation policies expose the inherited setting, team ceiling and versioned writes', async ({ page }) => {
  const data = await fixtures(page)
  const writes: unknown[] = []
  const policy = (path: string, team: boolean) =>
    page.route('**/api/v1/' + path + '/activation-policy', (r) => {
      if (r.request().method() === 'PUT') writes.push(r.request().postDataJSON())
      return r.fulfill({
        json: {
          policy: team ? 'inherit' : 'human',
          effective: 'human',
          access_version: 14,
          source: 'Field guides',
          team_blocked: team,
        },
      })
    })
  await policy('projects/project', false)
  await policy('items/guide', true)
  await page.goto(origin + '/')
  await button(page, 'Agent activation').click()
  const dialog = page.getByRole('dialog')
  const choice = dialog.getByLabel('Agent activation policy')
  await expect(choice.locator('option')).toHaveCount(2)
  await choice.selectOption('allow')
  await button(dialog, 'Save policy').click()
  await expect(dialog).toHaveCount(0)
  await page.goto(origin + '/p/guide')
  await button(page, 'Page actions').click()
  await button(dialog, 'Agent activation').click()
  await expect(dialog).toContainText('Site settings block agent activation')
  await expect(choice).toHaveValue('inherit')
  await choice.selectOption('human')
  await button(dialog, 'Save policy').click()
  await expect(dialog).toHaveCount(0)
  expect(writes).toEqual([
    { operation_id: operation, access_version: 14, policy: 'allow' },
    { operation_id: operation, access_version: 14, policy: 'human' },
  ])
  data.verify()
})

test('discard requires explicit confirmation and only never-active versions can be discarded', async ({
  page,
}) => {
  const data = await fixtures(page)
  let count = 0
  await page.route('**/api/v1/submissions/four/discard', (r) => {
    expect(r.request().postDataJSON()).toEqual({ operation_id: operation })
    count++
    return r.fulfill({ json: { ...entry, status: 'discarded' } })
  })
  await page.goto(origin + '/versions/two')
  await expect(page.getByText('Previously active')).toBeVisible()
  await expect(button(page, 'Discard version')).toHaveCount(0)
  await page.goto(origin + '/versions/four')
  await button(page, 'Discard version').click()
  await button(page, 'Cancel').click()
  expect(count).toBe(0)
  await button(page, 'Discard version').click()
  await button(page.getByRole('dialog'), 'Discard version').click()
  await expect(page).toHaveURL(origin + '/drafts')
  expect(count).toBe(1)
  data.verify()
})

test('sharing snapshots exclude inactive and withdrawn versions', async ({ page }) => {
  const data = await fixtures(page)
  await page.route('**/api/v1/pages/guide/versions*', (r) =>
    r.fulfill({ json: { items: [...rows, { ...rows[2], revision: 1, withdrawn: true }], next_cursor: null } }),
  )
  await page.goto(origin + '/p/guide')
  await button(page, 'Share').click()
  const dialog = page.getByRole('dialog')
  await button(dialog, 'Links').click()
  await expect(dialog.getByRole('combobox', { name: 'Version', exact: true }).locator('option')).toHaveText([
    'v3',
    'v2',
  ])
  data.verify()
})

test('colliding first activation titles keep the working file and can be renamed repeatedly', async ({ page }) => {
  const data = await fixtures(page)
  await page.route('**/api/v1/editor/drafts', (r) =>
    r.fulfill({
      json: {
        ...working,
        version_no: null,
        base_activation: 0,
        base_revision: null,
        live_revision: null,
        activation_no: 0,
      },
    }),
  )
  let attempts = 0
  await page.route('**/api/v1/editor/drafts/private/version', (r) => {
    expect(r.request().postDataJSON()).toEqual({
      operation_id: operation,
      manifest_hash: working.manifest_hash,
      activate: true,
    })
    attempts++
    if (attempts <= 2)
      return r.fulfill({
        status: 409,
        json: { error: { code: 'title_unavailable', message: 'Choose a different title.' } },
      })
    return r.fulfill({ json: { ...entry, status: 'active', version_no: 1 } })
  })
  const renames: unknown[] = []
  await page.route('**/api/v1/items/guide', (r) => {
    expect(r.request().method()).toBe('PATCH')
    const body = r.request().postDataJSON()
    renames.push(body)
    return r.fulfill({ json: { id: 'guide', title: body.title, version: 17 + renames.length } })
  })
  await page.goto(origin + '/new')
  await page.getByLabel('Page title').fill(title)
  await page.getByLabel('File contents').fill(html(4))
  const dialog = page.getByRole('dialog')
  for (const name of ['New observations', 'New observations 2']) {
    await button(page, 'Save and activate').click()
    await button(dialog, 'Save and activate').click()
    await expect(dialog.getByRole('alert')).toContainText('different title')
    await dialog.getByLabel('New page title').fill(name)
    await button(dialog, 'Rename page').click()
    await expect(page.getByRole('main').getByRole('heading', { name, exact: true })).toBeVisible()
    await expect(page.getByLabel('File contents')).toHaveValue(html(4))
  }
  expect(renames).toEqual([
    { operation_id: operation, title: 'New observations', expected_version: 17 },
    { operation_id: operation, title: 'New observations 2', expected_version: 18 },
  ])
  await button(page, 'Save and activate').click()
  await button(dialog, 'Save and activate').click()
  await expect(page).toHaveURL(origin + '/p/guide')
  expect(attempts).toBe(3)
  data.verify()
})

test('a blocked author warning is visible and the saved version cannot be activated', async ({ page }) => {
  const data = await fixtures(page)
  await page.route('**/api/v1/submissions/four/version', (r) =>
    r.fulfill({ json: { ...entry, can_activate: false, author_warning: 'This credential is blocked.' } }),
  )
  await page.goto(origin + '/versions/four')
  await expect(page.getByText('This credential is blocked.')).toBeVisible()
  await expect(button(page, 'Activate')).toHaveCount(0)
  await button(page, 'Version history').click()
  await button(page.locator('.version-row').first(), 'Activate').click()
  await expect(page.getByRole('dialog').getByRole('alert')).toContainText('This credential is blocked.')
  await expect(button(page, 'Activate v4')).toHaveCount(0)
  expect(data.requests.some((r) => r.path.endsWith('/activations'))).toBe(false)
  data.verify()
})
