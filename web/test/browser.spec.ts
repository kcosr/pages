import { test, expect } from '@playwright/test'
import { preview, type PreviewServer } from 'vite'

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

test('bundled guide includes the sign-in image and accessible zoom', async ({ page }) => {
  await page.goto(origin + '/help')
  await page.getByLabel('Find a task').fill('Open your first page')
  await page.getByRole('link', { name: 'Open your first page' }).click()
  await expect(page).toHaveURL(origin + '/help/start')
  await expect(page.getByRole('heading', { name: 'Open your first page' })).toBeVisible()
  const enlarge = page.getByRole('button', { name: /^Enlarge / }).first()
  await expect
    .poll(() => enlarge.locator('img').evaluate((el) => (el as HTMLImageElement).naturalWidth))
    .toBeGreaterThan(300)
  await enlarge.click()
  await expect(page.getByRole('dialog').locator('img')).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(page.getByRole('dialog')).toHaveCount(0)
  await page.goto(origin + '/help/bogus')
  await expect(page.getByText('Article not found')).toBeVisible()
})

test('public frame is removed if its grant cannot be renewed', async ({ page }) => {
  await page.clock.install()
  const grants = {
    url: 'https://content.example.test/v/fake/index.html',
    ticket: 'fake',
    version_no: 1,
    title: 'Demo',
    expires_at: new Date(Date.now() + 65000).toISOString(),
  }
  await page.route('**/api/v1/session', (r) =>
    r.fulfill({ status: 401, json: { error: { code: 'unauthorized', message: 'Sign in' } } }),
  )
  await page.route('**/api/v1/links/redeem', (r) => r.fulfill({ json: grants }))
  await page.route('**/api/v1/views/renew', (r) =>
    r.fulfill({ status: 403, json: { error: { code: 'revoked', message: 'Expired' } } }),
  )
  await page.route('https://content.example.test/**', (r) => r.fulfill({ contentType: 'text/html', body: 'Live' }))
  await page.goto(origin + '/s#test-secret')
  await expect(page).toHaveURL(origin + '/s')
  await expect(page.locator('iframe')).toBeVisible()
  await page.clock.fastForward(46000)
  await expect(page.locator('iframe')).toHaveCount(0)
  await expect(page.getByRole('alert')).toContainText('Access expired')
})

test('a superseded grant preserves running content beyond the file deadline until reload', async ({ page }) => {
  await page.clock.install()
  const grants = {
    url: 'https://content.example.test/v/fake/index.html',
    ticket: 'fake',
    version_no: 1,
    title: 'Demo',
    expires_at: new Date(Date.now() + 65000).toISOString(),
  }
  await page.route('**/api/v1/session', (r) =>
    r.fulfill({ status: 401, json: { error: { code: 'unauthorized', message: 'Sign in' } } }),
  )
  await page.route('**/api/v1/links/redeem', (r) => r.fulfill({ json: grants }))
  await page.route('**/api/v1/views/renew', (r) =>
    r.fulfill({ status: 409, json: { error: { code: 'active_version_changed', message: 'New version' } } }),
  )
  await page.route('https://content.example.test/**', (r) =>
    r.fulfill({ contentType: 'text/html', body: '<input aria-label="Notes">' }),
  )
  await page.goto(origin + '/s#test-secret')
  const input = page.frameLocator('iframe').getByLabel('Notes')
  await input.fill('Reading')
  await page.clock.fastForward(46000)
  await expect(page.getByRole('button', { name: 'Open latest' })).toBeVisible()
  await expect(input).toHaveValue('Reading')
  await page.clock.fastForward(20000)
  await expect(input).toHaveValue('Reading')
  await expect(page.getByRole('button', { name: 'Open latest' })).toBeVisible()
})

import { install } from './shell'

test('breadcrumb and sidebar preserve a running frame through pinning, search, focus and resize', async ({
  page,
}) => {
  const data = await install(page)
  await page.goto(origin + '/')
  const main = page.getByRole('main')
  await main.getByRole('button', { name: 'Field guides', exact: true }).click()
  await main.getByRole('button', { name: 'Through Webb’s eyes', exact: true }).click()
  const frame = page.frameLocator('iframe')
  await frame.getByLabel('Notes').fill('Reading')
  await frame.getByLabel('Notes').evaluate((el) => el.ownerDocument.defaultView!.scrollTo(0, 240))
  const name = page.getByRole('complementary').getByText('Through Webb’s eyes', { exact: true })
  await expect(name).toBeVisible()
  await page.evaluate(() => document.fonts.ready)
  expect(await name.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true)
  await page.getByLabel('Filter titles').fill('webb')
  await expect(page.getByRole('complementary').locator('mark')).toHaveText('Webb')
  await page.keyboard.press('Escape')
  await page.getByLabel('Unpin sidebar').click()
  await page.mouse.move(2, 200)
  await expect(page.getByRole('complementary')).toBeVisible()
  await page.getByLabel('Pin sidebar').click()
  await page.getByLabel('Focus mode').click()
  await expect(page.locator('iframe')).toHaveCSS('height', '760px')
  await page.getByLabel('Show navigation').click()
  await page.getByRole('button', { name: 'Search', exact: true }).click()
  await page.getByLabel('Search the library', { exact: true }).filter({ visible: true }).last().fill('Webb')
  await expect(page.locator('dialog mark')).toHaveText('Webb')
  await page.keyboard.press('Escape')
  await expect(page.getByRole('dialog')).toHaveCount(0)
  await page.setViewportSize({ width: 390, height: 820 })
  await expect(frame.getByLabel('Notes')).toHaveValue('Reading')
  expect(await frame.getByLabel('Notes').evaluate((el) => el.ownerDocument.defaultView!.scrollY)).toEqual(240)
  expect(data.requests.filter((r) => r.path === '/views')).toHaveLength(1)
  await page.getByRole('navigation', { name: 'Breadcrumb' }).getByRole('button', { name: 'Field guides' }).click()
  await expect(main.getByRole('heading', { name: 'Field guides' })).toBeVisible()
  data.verify()
})

test('private draft becomes an inactive first version and readers see it only after confirmed activation', async ({
  page,
}) => {
  const data = await install(page)
  await page.goto(origin + '/new')
  await page.getByLabel('Page title').fill('Example')
  await page.getByLabel('File contents').fill('<h1>Example</h1>')
  await page.getByLabel('New file').click()
  await page.getByLabel('Relative path').fill('js/main.js')
  await page.getByRole('button', { name: 'Add file', exact: true }).click()
  await page.getByLabel('File contents').fill('document.title = "Test"')
  await page.getByRole('button', { name: 'Save draft' }).click()
  await expect(page.getByRole('status').filter({ hasText: 'Private draft saved' })).toBeVisible()
  await expect(page.getByText('Private draft saved', { exact: true })).toHaveCount(1)
  expect(data.requests.find((r) => r.path === '/editor/drafts')?.body).toMatchObject({
    title: 'Example',
    project_id: 'project',
    files: [
      { path: 'index.html', data_base64: btoa('<h1>Example</h1>') },
      { path: 'js/main.js', data_base64: btoa('document.title = "Test"') },
    ],
  })
  await page.getByRole('button', { name: 'Save version' }).click()
  await expect(page).toHaveURL(origin + '/versions/working')
  expect(data.requests.find((r) => r.path === '/editor/drafts/working/version')?.body).toEqual({
    operation_id: expect.any(String),
    manifest_hash: 'hash',
    activate: false,
  })
  await expect(page.getByText('Inactive', { exact: true })).toBeVisible()
  await expect(page.locator('iframe')).toHaveCount(0)
  await page.getByRole('button', { name: 'Activate', exact: true }).click()
  expect(data.requests.some((r) => r.path.endsWith('/activations'))).toBe(false)
  await page.getByRole('button', { name: 'Activate v1', exact: true }).click()
  await expect(page.locator('iframe')).toBeVisible()
  expect(data.requests.find((r) => r.path.endsWith('/activations'))?.body).toEqual({
    operation_id: expect.any(String),
    version_no: 1,
    expected_activation: 0,
  })
  data.verify()
})

test('trash is confirmed with the exact preview', async ({ page }) => {
  const data = await install(page)
  await page.goto(origin + '/p/guide')
  await page.getByLabel('Page actions').click()
  await page.getByRole('button', { name: 'Move to Trash' }).click()
  await page.getByRole('button', { name: 'Review changes' }).click()
  await expect(page.getByText(/3 versions/)).toBeVisible()
  expect(data.requests.filter((r) => r.path.endsWith('/trash'))).toHaveLength(0)
  await page.getByRole('button', { name: 'Move to Trash' }).click()
  await expect(page).toHaveURL(origin + '/')
  expect(data.requests.find((r) => r.path.endsWith('/trash'))?.body).toMatchObject({
    confirmation: 'exact',
    expected_version: 1,
  })
  data.verify()
})

test('single account keeps Microsoft and shared controls hidden, while team administrators can manage them', async ({
  page,
}) => {
  const single = await install(page)
  await page.goto(origin + '/admin')
  await expect(page.getByRole('heading', { name: 'Site settings' })).toBeVisible()
  await expect(page.getByRole('heading', { name: 'Agent activation' })).toHaveCount(0)
  await expect(page.getByRole('button', { name: 'Microsoft Entra' })).toHaveCount(0)
  await expect(page.getByLabel('Select project')).toHaveCount(0)
  expect(single.requests.some((r) => r.path === '/admin/activation-policy')).toBe(false)
  single.verify()
  const team = await install(page, { team: true })
  await page.goto(origin + '/admin')
  await page.getByLabel('Allow agent activation in shared projects').check()
  await page.getByRole('button', { name: 'Save activation policy' }).click()
  await expect.poll(() => team.requests.filter((r) => r.body.allow_team_activation === true).length).toBe(1)
  await page.getByRole('button', { name: 'Groups' }).click()
  await page.getByRole('button', { name: 'Members', exact: true }).click()
  await expect(page.getByText('2 projects may be affected.')).toBeVisible()
  await page.keyboard.press('Escape')
  await page.getByRole('button', { name: 'Microsoft Entra' }).click()
  await page.getByLabel('Microsoft sign-in', { exact: true }).check()
  await page.getByRole('button', { name: 'Add mapping' }).click()
  await expect(page.getByLabel('Allow sign-in')).toBeVisible()
  team.verify()
})
