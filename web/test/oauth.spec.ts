import { test, expect, type Page, type Locator, type Route } from '@playwright/test'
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
const operation = expect.stringMatching(/^[a-f0-9-]{36}$/)
const app = {
  client_id: 'sample-app',
  client_type: 'confidential',
  name: 'Observation assistant',
  redirect_uri: 'https://assistant.example.test/return?workspace=sky',
  scopes: ['browse', 'submit'],
}
const requestId = '9d037d4c-3dad-4e1c-b955-67097bef84ea'
const authorization = '/authorize/' + requestId

function write(route: Route, method = 'POST') {
  const request = route.request()
  expect(request.method()).toBe(method)
  expect(request.headers()['x-csrf-token']).toBe('fixture')
  return request.postDataJSON()
}
async function fits(container: Locator) {
  expect(await container.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true)
}

test('administrator registers a confidential client, sees the secret once and confirms suspension', async ({
  page,
}) => {
  const data = await install(page, { team: true })
  const endpoint = '**/api/v1/admin/oauth/clients'
  let registered = false
  const client = { ...app, enabled: true, connected_count: 2 }
  await page.route(endpoint, (route) => {
    if (route.request().method() === 'GET') return route.fulfill({ json: { items: registered ? [client] : [] } })
    expect(write(route)).toEqual({
      name: app.name,
      client_type: app.client_type,
      redirect_uri: app.redirect_uri,
      scopes: app.scopes,
      operation_id: operation,
    })
    registered = true
    return route.fulfill({ json: { ...client, client_secret: 'fixture-secret' } })
  })
  await page.route(endpoint + '/' + client.client_id, (route) => {
    expect(write(route, 'PUT')).toEqual({ enabled: !client.enabled, operation_id: operation })
    client.enabled = !client.enabled
    client.connected_count = 0
    return route.fulfill({ json: client })
  })
  await page.setViewportSize({ width: 360, height: 600 })
  await page.goto(origin + '/admin')
  await button(page, 'OAuth clients').click()
  await button(page, 'Register client').click()
  const form = page.getByRole('dialog')
  await form.getByLabel('Client name').fill(app.name)
  await form.getByLabel('Client type').selectOption('confidential')
  await form.getByLabel('Redirect URI').fill(app.redirect_uri)
  await form.getByLabel('Publish to shared audiences').check()
  await expect(form.getByLabel('Publish immediately when policy permits')).toBeChecked()
  await expect(form.getByLabel('Submit drafts')).toBeChecked()
  await form.getByLabel('Publish immediately when policy permits').uncheck()
  await expect(form.getByLabel('Publish to shared audiences')).not.toBeChecked()
  await fits(form)
  await button(form, 'Register client').click()
  await expect(form.getByLabel('Client ID')).toHaveValue(client.client_id)
  await expect(form.getByLabel('Client secret')).toHaveValue('fixture-secret')
  await fits(form)
  await button(form, 'Done').click()
  await expect(page.getByLabel('Client secret')).toHaveCount(0)
  await expect(page.getByRole('main')).not.toContainText('fixture-secret')
  await fits(page.getByRole('main'))
  await button(page, 'Disable').click()
  await expect(form).toContainText('2 active connections')
  await expect(form).toContainText('Pending proposals from these connections can no longer be published')
  await page.keyboard.press('Escape')
  expect(client.enabled).toBe(true)
  await button(page, 'Disable').click()
  await button(form, 'Disable client').click()
  await expect(page.getByText('Disabled', { exact: true })).toBeVisible()
  await button(page, 'Enable').click()
  await button(form, 'Enable client').click()
  await expect(page.getByText('0 active connections')).toBeVisible()
  data.verify()
})

async function consent(page: Page, accept: (route: Route) => Promise<void>) {
  const data = await install(page, { team: true })
  const decisions: unknown[] = []
  await page.route('**/api/v1/oauth/requests/' + requestId, (route) => {
    if (route.request().method() === 'GET')
      return route.fulfill({
        json: {
          ...app,
          id: requestId,
          resource: origin + '/mcp',
          expires_at: new Date(Date.now() + 600000).toISOString(),
        },
      })
    decisions.push(write(route))
    return accept(route)
  })
  await page.route('https://assistant.example.test/**', (route) => {
    expect(route.request().headers()['referer']).toBeUndefined()
    return route.fulfill({ contentType: 'text/html', body: '<p>Returned to app</p>' })
  })
  return { ...data, decisions }
}

test('sign-in preserves the consent path and keyboard approval grants only selected projects', async ({
  page,
}) => {
  const callback = app.redirect_uri + '&code=fake&iss=' + encodeURIComponent(origin)
  const auth = await consent(page, (route) => route.fulfill({ json: { redirect_uri: callback } }))
  let signedIn = false
  await page.route('**/api/v1/session', (route) => {
    if (route.request().method() === 'POST') {
      expect(route.request().postDataJSON()).toEqual({ login: 'ada', password: 'example' })
      signedIn = true
      return route.fulfill({
        json: {
          user_id: 'ada',
          local_login: 'ada',
          display_name: 'Ada',
          multi_user: true,
          project_id: 'project',
          csrf_token: 'fixture',
        },
      })
    }
    return signedIn ? route.fallback() : route.fulfill({ status: 401, json: { error: { message: 'Sign in' } } })
  })
  await page.route('**/api/v1/auth/options', (r) => r.fulfill({ json: { microsoft_enabled: true } }))
  await page.route('**/api/v1/projects?*', (r) =>
    r.fulfill({
      json: {
        items: [
          { id: 'project', name: 'My pages' },
          { id: 'team', name: 'Night sky' },
        ],
        next_cursor: null,
      },
    }),
  )
  await page.setViewportSize({ width: 320, height: 530 })
  await page.goto(origin + authorization)
  await expect(page.getByRole('link', { name: 'Sign in with Microsoft' })).toHaveAttribute(
    'href',
    '/auth/microsoft/start?return_to=' + encodeURIComponent(authorization),
  )
  await page.getByLabel('Username').fill('ada')
  await page.getByLabel('Password').fill('example')
  await page.keyboard.press('Enter')
  await expect(page).toHaveURL(origin + authorization)
  await expect(page.getByRole('heading', { name: 'Connect Observation assistant to Pages?' })).toBeVisible()
  await expect(page.getByRole('complementary')).toHaveCount(0)
  await expect(page.getByText(app.redirect_uri, { exact: true })).toBeVisible()
  await expect(page.getByText('Signed in as Ada', { exact: false })).toBeVisible()
  await expect(page.getByRole('group', { name: 'Permissions' })).toContainText('Submit drafts')
  await expect(page.getByText('Resource · ' + origin + '/mcp')).toBeVisible()
  await expect(page.getByLabel('My pages')).toBeChecked()
  await page.getByLabel('My pages').uncheck()
  const approve = button(page, 'Allow access')
  await expect(approve).toBeDisabled()
  await page.getByLabel('Night sky').check()
  await fits(page.getByRole('main'))
  expect(auth.decisions).toEqual([])
  await approve.focus()
  await page.keyboard.press('Enter')
  await expect(page).toHaveURL(callback)
  expect(auth.decisions).toEqual([{ approve: true, project_ids: ['team'] }])
  auth.verify()
})

test('a person can deny consent even if the project list is unavailable', async ({ page }) => {
  const callback = app.redirect_uri + '&error=access_denied&iss=' + encodeURIComponent(origin)
  const auth = await consent(page, (route) => route.fulfill({ json: { redirect_uri: callback } }))
  await page.route('**/api/v1/projects?*', (r) =>
    r.fulfill({ status: 503, json: { error: { message: 'Projects unavailable' } } }),
  )
  await page.goto(origin + authorization)
  await expect(page.getByRole('alert')).toContainText('Projects unavailable')
  await expect(button(page, 'Allow access')).toBeDisabled()
  await button(page, 'Deny access').click()
  await expect(page).toHaveURL(callback)
  expect(auth.decisions).toEqual([{ approve: false, project_ids: [] }])
  auth.verify()
})

test('a changed return address cannot receive the decision', async ({ page }) => {
  const auth = await consent(page, (route) =>
    route.fulfill({ json: { redirect_uri: 'https://assistant.example.test/other?code=fake' } }),
  )
  await page.goto(origin + authorization)
  await button(page, 'Allow access').click()
  await expect(page.getByRole('alert')).toContainText('return address changed')
  await expect(page).toHaveURL(origin + authorization)
  expect(auth.decisions).toEqual([{ approve: true, project_ids: ['project'] }])
  auth.verify()
})

test('an ambiguous network failure never repeats a consent decision', async ({ page }) => {
  const auth = await consent(page, (route) => route.abort())
  await page.goto(origin + authorization)
  await button(page, 'Allow access').click()
  await expect(page.getByRole('alert')).toContainText('Check Connected apps')
  await expect(button(page, 'Allow access')).toHaveCount(0)
  expect(auth.decisions).toHaveLength(1)
  auth.verify()
})

test('an expired consent link cannot open the library or grant access', async ({ page }) => {
  const data = await install(page)
  await page.route('**/api/v1/oauth/requests/' + requestId, (route) =>
    route.fulfill({ status: 404, json: { error: { message: 'Unavailable' } } }),
  )
  await page.goto(origin + authorization)
  await expect(page.getByRole('alert')).toContainText('expired')
  await expect(button(page, 'Allow access')).toHaveCount(0)
  await expect(page.getByRole('link', { name: 'Open Account and tokens' })).toHaveAttribute('href', '/account')
  expect(data.requests.map((r) => r.path)).not.toContain('/projects')
  data.verify()
})

test('turning off manual tokens preserves account review, app disconnect and token revocation', async ({
  page,
}) => {
  const data = await install(page)
  const now = new Date().toISOString()
  const expires_at = new Date(Date.now() + 86400000).toISOString()
  const details = { project_ids: ['project'], scopes: app.scopes, last_used_at: null, expires_at }
  let connected = true,
    revoked = false
  await page.route('**/api/v1/account/connections', (route) =>
    route.fulfill({
      json: {
        items: connected
          ? [
              {
                ...details,
                client_id: app.client_id,
                name: app.name,
                resource: origin + '/api/v1',
                id: 'grant',
                created_at: now,
              },
            ]
          : [],
      },
    }),
  )
  await page.route('**/api/v1/account/connections/grant/revoke', (route) => {
    expect(write(route)).toEqual({ operation_id: operation })
    connected = false
    return route.fulfill({ json: { revoked: true } })
  })
  await page.route('**/api/v1/account/tokens', (route) =>
    route.fulfill({
      json: {
        items: [
          {
            ...details,
            id: 'manual',
            label: 'Field guide updates',
            issued_at: now,
            revoked_at: revoked ? now : null,
          },
        ],
      },
    }),
  )
  await page.route('**/api/v1/account/tokens/manual/revoke', (route) => {
    expect(write(route)).toEqual({ operation_id: operation, security: true })
    revoked = true
    return route.fulfill({ json: { revoked: true } })
  })
  await page.setViewportSize({ width: 350, height: 580 })
  await page.goto(origin + '/account')
  await expect(page.getByText(/Suspended · Expires/)).toBeVisible()
  await expect(button(page, 'New token')).toHaveCount(0)
  await expect(page.locator('.connection-row')).toContainText('My pages')
  await fits(page.getByRole('main'))
  await button(page, 'Disconnect').click()
  await expect(page.getByRole('dialog')).toContainText(origin + '/api/v1')
  await expect(page.getByRole('dialog')).toContainText('blocks publication of its pending proposals')
  expect(connected).toBe(true)
  await button(page, 'Disconnect app').click()
  await expect(page.getByText(/No connected apps/)).toBeVisible()
  await button(page, 'Revoke').click()
  await page.getByLabel('Security incident').check()
  await button(page, 'Revoke token').click()
  await expect(page.getByText(/^Revoked /)).toBeVisible()
  data.verify()
})

test('site settings opt in to API tokens without submitting diagnostic counts', async ({ page }) => {
  const data = await install(page)
  await page.goto(origin + '/admin')
  const toggle = page.getByLabel('Allow API tokens')
  await expect(toggle).not.toBeChecked()
  await toggle.check()
  await button(page, 'Save site settings').click()
  await expect(page.getByRole('status').filter({ hasText: 'Site settings saved' })).toBeVisible()
  expect(data.requests.find((r) => r.path === '/admin/settings' && r.body.operation_id)?.body).toEqual({
    operation_id: operation,
    allow_api_tokens: true,
    public_links: false,
    index_text: true,
    allow_empty_trash: false,
    access_version: 2,
  })
  data.verify()
})

test('manual token creation submits only the selected projects, permissions and lifetime', async ({ page }) => {
  const data = await install(page, { apiTokens: true })
  await page.route('**/api/v1/account/tokens', (route) => {
    if (route.request().method() === 'GET') return route.fallback()
    expect(write(route)).toEqual({
      label: 'Reports',
      expires_days: 14,
      project_ids: ['project'],
      scopes: ['browse', 'submit', 'source'],
      operation_id: operation,
    })
    return route.fulfill({ json: { id: 'sample', secret: 'fixture-token' } })
  })
  await page.goto(origin + '/account')
  await button(page, 'New token').click()
  await page.getByLabel('Token name').fill('Reports')
  await page.getByLabel('Expiry in days').fill('14')
  await page.getByLabel('Read published source and history').check()
  await button(page, 'Create token').click()
  await expect(page.getByLabel('API token', { exact: true })).toHaveValue('fixture-token')
  await button(page, 'Done').click()
  await expect(page.getByLabel('API token', { exact: true })).toHaveCount(0)
  data.verify()
})
