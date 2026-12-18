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
  base_version: 3,
  active_version: 3,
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
const rows = [entry, active, previous]
const item = {
  id: 'guide',
  kind: 'page',
  role: 'owner',
  active_version: 3,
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
    read(r, Number(new URL(r.request().url()).searchParams.get('version_no'))),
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

for (const action of [
  'Save draft',
  'Save version',
  'Save version after edits',
  'Save and activate',
  'Discard draft',
]) {
  test('late ' + action + ' cannot change another editor or lose its unsaved warning', async ({ page }) => {
    const data = await install(page)
    await page.goto(origin)
    await button(page, 'New page').click()
    await page.getByLabel('Page title').fill('First')
    const savingDraft = action === 'Save draft' || action === 'Save version after edits'
    if (!savingDraft) {
      await button(page, 'Save draft').click()
      await expect(page.getByText('Private draft saved', { exact: true })).toBeVisible()
    }
    const path =
      '/editor/drafts' + (savingDraft ? '' : action === 'Discard draft' ? '/working/discard' : '/working/version')
    let hold!: (request: Route) => void
    const pending = new Promise<Route>((resolve) => {
      hold = resolve
    })
    await page.route('**/api/v1' + path, hold)
    await button(page, action === 'Save version after edits' ? 'Save version' : action).click()
    if (action === 'Discard draft' || action === 'Save and activate')
      await button(page.getByRole('dialog'), action).click()
    const request = await pending
    if (savingDraft) page.once('dialog', (d) => d.accept())
    await page.goBack()
    await button(page, 'New page').click()
    const secondUrl = page.url()
    await page.getByLabel('Page title').fill('Second')
    await page.getByLabel('File contents').fill(html(2))
    const response = page.waitForResponse(request.request().url())
    await request.fulfill({ json: savingDraft ? { ...working, submission_id: 'working' } : entry })
    await (await response).finished()
    await page.evaluate(
      () => new Promise<void>((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve()))),
    )
    expect(page.url()).toBe(secondUrl)
    expect(data.requests.some((r) => r.path.endsWith('/version'))).toBe(false)
    const dialogs: string[] = []
    page.once('dialog', (d) => {
      dialogs.push(d.message())
      return d.dismiss()
    })
    await button(page, 'Search').click()
    expect(dialogs).toEqual(['Discard unsaved changes?'])
    await expect(page.getByLabel('File contents')).toHaveValue(html(2))
    data.verify()
  })
}

test('canceling Back keeps the latest saved draft URL after creation and replacement', async ({ page }) => {
  const data = await fixtures(page)
  await page.goto(origin)
  await button(page, 'New page').click()
  await page.getByLabel('Page title').fill(title)
  const contents = page.getByLabel('File contents')
  for (const id of ['working', 'private']) {
    if (id === 'private') await page.route('**/api/v1/editor/drafts', (r) => r.fulfill({ json: working }))
    await contents.fill(html(id === 'working' ? 3 : 4))
    await button(page, 'Save draft').click()
    const saved = origin + '/p/guide/edit?draft=' + id
    await expect(page).toHaveURL(saved)
    await contents.fill('Not saved')
    page.once('dialog', (d) => d.dismiss())
    await page.goBack()
    await expect(page).toHaveURL(saved)
    await expect(contents).toHaveValue('Not saved')
  }
  page.once('dialog', (d) => d.accept())
  await page.reload()
  await expect(contents).toHaveValue(html(4))
  data.verify()
})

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
    expected_active_version: 3,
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
    return r.fulfill({ json: { ...entry, status: 'active', active_version: 4, activation_no: 8 } })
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
  await page.route('**/api/v1/pages/guide', (r) =>
    r.fulfill({ json: { ...item, active_version: 2, activation_no: 6 } }),
  )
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
    r.fulfill({ json: { items: [...rows, { ...rows[2], version_no: 1, withdrawn: true }], next_cursor: null } }),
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
        base_version: null,
        active_version: null,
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

async function refocusVersion(page: Page) {
  const response = page.waitForResponse((r) => r.url().endsWith('/api/v1/submissions/four/version'))
  await page.evaluate(() => window.dispatchEvent(new Event('focus')))
  await response
}

test('standalone version focus keeps an unchanged preview, then removes its files when discarded', async ({
  page,
}) => {
  const data = await fixtures(page)
  let discarded = false
  const hidden = { ...entry, active_version: null, can_manage_policy: false, can_withdraw: false, can_trash: true }
  await page.route('**/api/v1/submissions/four/version', (r) =>
    r.fulfill({
      json: discarded
        ? {
            ...hidden,
            status: 'discarded',
            can_activate: false,
            can_discard: false,
            can_edit: false,
            files: [],
          }
        : hidden,
    }),
  )
  await page.goto(origin + '/versions/four')
  await expect(button(page, 'Agent activation')).toHaveCount(0)
  await expect(button(page, 'Version history')).toBeVisible()
  await button(page, 'Preview').click()
  const input = page.frameLocator('iframe').getByLabel('Notes')
  await input.fill('Keep these notes')
  await refocusVersion(page)
  await expect(input).toHaveValue('Keep these notes')
  expect(data.requests.filter((r) => r.path === '/views')).toHaveLength(1)
  discarded = true
  await refocusVersion(page)
  await expect(page.getByText('Discarded', { exact: true })).toBeVisible()
  await expect(page.locator('dialog,iframe,.file-change')).toHaveCount(0)
  for (const label of [
    'Activate',
    'Discard version',
    'Version history',
    'Edit a copy',
    'Preview',
    'Agent activation',
  ]) {
    await expect(button(page, label)).toHaveCount(0)
  }
  await expect(button(page, 'Move to Trash')).toBeVisible()
  data.verify()
})

test('focus keeps confirmation focus without accepting an activation against a newer counter', async ({
  page,
}) => {
  const data = await fixtures(page)
  let phase: 'stable' | 'changed' | 'activated' = 'stable'
  let unlock!: () => void
  const wait = new Promise<void>((resolve) => {
    unlock = resolve
  })
  let pending = false
  await page.route('**/api/v1/submissions/four/version', async (r) => {
    if (pending) await wait
    await r.fulfill({
      json:
        phase === 'stable'
          ? entry
          : phase === 'changed'
            ? { ...entry, activation_no: 7 }
            : {
                ...entry,
                activation_no: 8,
                active_version: 4,
                status: 'active',
                can_activate: false,
                can_discard: false,
              },
    })
  })
  await page.goto(origin + '/versions/four')
  await button(page, 'Activate').click()
  const confirm = button(page, 'Activate v4')
  await confirm.focus()
  pending = true
  const updated = refocusVersion(page)
  await expect(confirm).toBeDisabled()
  await page.keyboard.press('Enter')
  await expect(confirm).toBeFocused()
  unlock()
  await updated
  await expect(confirm).toBeEnabled()
  await expect(confirm).toBeFocused()
  phase = 'changed'
  await refocusVersion(page)
  await expect(page.getByRole('dialog')).toHaveCount(0)
  await button(page, 'Activate').click()
  await expect(page.getByRole('dialog')).toContainText('The active version has changed')
  await page.keyboard.press('Escape')
  await button(page, 'Discard version').click()
  await expect(page.getByRole('dialog')).toBeVisible()
  phase = 'activated'
  await refocusVersion(page)
  await expect(page.getByText('Active', { exact: true })).toBeVisible()
  await expect(page.getByRole('dialog')).toHaveCount(0)
  await expect(button(page, 'Activate')).toHaveCount(0)
  await expect(button(page, 'Discard version')).toHaveCount(0)
  expect(data.requests.some((r) => r.path.endsWith('/activations') || r.path.endsWith('/discard'))).toBe(false)
  data.verify()
})

test('focus rechecks the owner flags and closes an obsolete history dialog on access denial', async ({ page }) => {
  const data = await fixtures(page)
  await page.goto(origin + '/versions/four')
  await button(page, 'Version history').click()
  await expect(page.getByRole('dialog').getByRole('button', { name: 'Withdraw' })).toHaveCount(2)
  await page.route('**/api/v1/submissions/four/version', (r) =>
    r.fulfill({ json: { ...entry, can_manage_policy: false, can_withdraw: false, can_discard: false } }),
  )
  await refocusVersion(page)
  await expect(page.getByRole('dialog')).toHaveCount(0)
  await expect(button(page, 'Agent activation')).toHaveCount(0)
  await expect(button(page, 'Discard version')).toHaveCount(0)
  await button(page, 'Version history').click()
  await expect(page.locator('.version-row')).toHaveCount(3)
  await expect(button(page, 'Withdraw')).toHaveCount(0)
  await page.route('**/api/v1/submissions/four/version', (r) =>
    r.fulfill({ status: 404, json: { error: { code: 'not_found', message: 'Version unavailable' } } }),
  )
  await refocusVersion(page)
  await expect(page.getByRole('main').getByRole('alert')).toContainText('Version unavailable')
  await expect(page.locator('.version-detail,dialog,.file-change')).toHaveCount(0)
  data.verify()
})

test('withdrawn private drafts offer confirmed discard without trying to open the files', async ({ page }) => {
  const data = await fixtures(page)
  await page.setViewportSize({ width: 320, height: 640 })
  let discarded = false
  await page.route('**/api/v1/drafts*', (r) => {
    const mine = new URL(r.request().url()).searchParams.get('status') === 'working'
    return r.fulfill({
      json: {
        items: mine && discarded ? [] : [{ ...(mine ? working : entry), withdrawn: true, can_edit: false }],
        next_cursor: null,
      },
    })
  })
  await page.route('**/api/v1/editor/drafts/private/discard', (r) => {
    discarded = true
    return r.fulfill({ json: { status: 'discarded' } })
  })
  await page.goto(origin + '/drafts')
  const row = page.locator('.draft-row')
  await expect(row).toContainText('Withdrawn')
  await button(page, 'My drafts').click()
  await expect(row).toContainText('Withdrawn')
  await expect(row).not.toContainText('Continue draft')
  await button(row, 'Discard draft').click()
  const dialog = page.getByRole('dialog')
  await expect(dialog).toBeVisible()
  await fits(dialog)
  const inset = await dialog.evaluate(
    (el) => el.querySelector('p')!.getBoundingClientRect().left - el.getBoundingClientRect().left,
  )
  expect(inset).toBeGreaterThan(8)
  await button(dialog, 'Cancel').click()
  expect(discarded).toBe(false)
  await button(row, 'Discard draft').click()
  await button(dialog, 'Discard draft').click()
  await expect(page.getByText('No private drafts')).toBeVisible()
  await expect(page).toHaveURL(origin + '/drafts')
  data.verify()
})

test('private-only Trash explains a disabled Empty Trash setting', async ({ page }) => {
  const data = await install(page)
  await page.route('**/api/v1/trash*', (r) =>
    r.fulfill({ json: { items: [], discarded_private_pages: 2, next_cursor: null } }),
  )
  await page.goto(origin + '/trash')
  const main = page.getByRole('main')
  await expect(main).toContainText('2 pages with only discarded private drafts')
  await expect(main).toContainText('An administrator must enable Empty Trash')
  await expect(main).not.toContainText('Trash is empty')
  await expect(button(main, 'Restore')).toHaveCount(0)
  await expect(button(main, 'Empty Trash')).toHaveCount(0)
  data.verify()
})

test('withdrawal accepts at most 500 characters and keeps entered text on an unchanged focus refresh', async ({
  page,
}) => {
  const data = await fixtures(page)
  const endpoint = '**/api/v1/pages/guide/versions/2/withdraw'
  await page.route(endpoint + '-preview', (r) =>
    r.fulfill({
      json: {
        versions: [2, 3, 4],
        affects_live: true,
        link_count: 1,
        preconditions: { item_version: 17, confirmation: 'exact' },
      },
    }),
  )
  const writes: unknown[] = []
  await page.route(endpoint, (r) => {
    writes.push(r.request().postDataJSON())
    return r.fulfill({ json: { withdrawn: true } })
  })
  await page.goto(origin + '/versions/four')
  await button(page, 'Version history').click()
  await button(page.locator('.version-row').last(), 'Withdraw').click()
  await expect(page.getByRole('dialog')).toContainText('v2, v3, v4')
  await expect(page.getByRole('dialog')).toContainText('Readers will lose access')
  const reason = page.getByRole('textbox', { name: 'Reason', exact: true })
  await expect(reason).toHaveAttribute('maxlength', '500')
  await reason.fill('x'.repeat(501))
  await refocusVersion(page)
  await expect(reason).toBeFocused()
  await expect(reason).toHaveValue('x'.repeat(500))
  await button(page, 'Withdraw package').click()
  await expect(page.getByRole('dialog')).toHaveCount(0)
  expect(writes).toEqual([
    {
      operation_id: operation,
      reason: 'x'.repeat(500),
      preconditions: { item_version: 17, confirmation: 'exact' },
    },
  ])
  data.verify()
})
