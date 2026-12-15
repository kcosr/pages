import { strict as assert } from 'node:assert'
import { createHash, randomBytes } from 'node:crypto'
import { once } from 'node:events'
import { createServer } from 'node:http'
import { openPagesMcp } from '../mcp_sdk.mjs'

const callback = 'http://127.0.0.1/oauth/callback'
const name = 'Observation assistant'
const button = (parent, label) => parent.getByRole('button', { name: label, exact: true })

// Receive the code as an installed app would. The local listener serves a blank
// response, never an echo of the query. Keep all secrets out of errors and PNGs.
async function authorize({ page, origin, sensitive }, client, { approve = true, figure } = {}) {
  const verifier = randomBytes(32).toString('base64url')
  const state = randomBytes(32).toString('base64url')
  sensitive.push(verifier, state)
  let result
  const receiver = createServer((request, response) => {
    const url = new URL(request.url, callback)
    if (url.pathname === '/oauth/callback') result = url.searchParams
    response.writeHead(200, { 'Cache-Control': 'no-store', 'Referrer-Policy': 'no-referrer' })
    response.end()
  })
  receiver.listen(0, '127.0.0.1')
  await once(receiver, 'listening')
  try {
    const target = new URL(callback)
    target.port = String(receiver.address().port)
    const request = { client_id: client, redirect_uri: target.href, resource: origin + '/mcp' }
    const params = new URLSearchParams({
      ...request,
      response_type: 'code',
      scope: 'browse submit',
      state,
      code_challenge_method: 'S256',
      code_challenge: createHash('sha256').update(verifier).digest('base64url'),
    })
    await page.goto('/oauth/authorize?' + params).catch(() => assert.fail('OAuth authorization failed'))
    await page.getByRole('heading', { name: 'Connect ' + name + ' to Pages?' }).waitFor()
    const permissions = page.getByRole('group', { name: 'Permissions' })
    const projects = page.getByRole('group', { name: 'Projects' })
    await permissions.getByText('Save versions', { exact: true }).waitFor()
    assert(await projects.getByRole('checkbox', { name: 'My pages' }).isChecked())
    const allow = button(page, 'Allow access')
    if (figure) await figure(page, 'oauth/consent', [permissions, projects, allow], ['left', 'left', 'right'])
    await (approve ? allow : button(page, 'Deny access')).click()
    await page
      .waitForURL((url) => url.origin === target.origin && url.pathname === target.pathname)
      .catch(() => assert.fail('Installed client did not receive the callback'))
    assert(result?.get('state') === state && result.get('iss') === origin, 'Unmatched authorization response')
    if (!approve) {
      assert(result.get('error') === 'access_denied' && !result.has('code'), 'Denial did not cancel consent')
      return
    }
    const code = result.get('code')
    assert(code, 'Expected authorization code')
    sensitive.push(code)
    const exchange = await fetch(origin + '/oauth/token', {
      method: 'POST',
      redirect: 'error',
      body: new URLSearchParams({ ...request, grant_type: 'authorization_code', code, code_verifier: verifier }),
    })
    assert.equal(exchange.status, 200)
    const tokens = await exchange.json()
    assert(tokens.access_token && tokens.refresh_token && tokens.resource === request.resource)
    sensitive.push(tokens.access_token, tokens.refresh_token)
    return tokens.access_token
  } finally {
    receiver.close()
    receiver.closeAllConnections()
  }
}

async function checkRevoked(origin, token) {
  const response = await fetch(origin + '/mcp', {
    method: 'POST',
    headers: {
      Authorization: 'Bearer ' + token,
      'Content-Type': 'application/json',
      Accept: 'application/json, text/event-stream',
      'MCP-Protocol-Version': '2025-11-25',
    },
    body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/list', params: {} }),
  })
  await response.body?.cancel()
  assert.equal(response.status, 401, 'An ended connection still authorizes MCP')
}

export async function capture(context) {
  const { page, origin, figure, project, folder, api } = context
  const click = (label) => button(page, label).click()
  const dialog = page.getByRole('dialog')
  const field = (label) => dialog.getByLabel(label, { exact: true })
  await page.setViewportSize({ width: 1000, height: 970 })
  await click('Management menu')
  await click('Settings')
  await click('OAuth clients')
  await click('Register client')
  await field('Client name').fill(name)
  const type = dialog.getByRole('combobox', { name: 'Client type' })
  await type.selectOption('public')
  await field('Redirect URI').fill(callback)
  await field('Save versions').check()
  const register = button(dialog, 'Register client')
  await figure(page, 'oauth/register', [
    field('Client name'),
    type,
    field('Redirect URI'),
    dialog.getByRole('group', { name: 'Permissions' }),
    register,
  ])
  await register.click()
  const id = field('Client ID')
  const client = await id.inputValue()
  assert(client)
  assert.equal(await field('Client secret').count(), 0)
  await page.setViewportSize({ width: 1000, height: 690 })
  await figure(page, 'oauth/registered', [id, button(dialog, 'Done')])
  await click('Done')

  await page.setViewportSize({ width: 900, height: 950 })
  await authorize(context, client, { approve: false })
  assert.equal((await api('/account/connections')).items.length, 0)
  const token = await authorize(context, client, { figure })
  const { call, close } = await openPagesMcp(origin, token)
  let receipt
  try {
    assert.deepEqual(
      (await call('list_projects')).items.map((item) => item.id),
      [project],
    )
    receipt = await call('create_page', {
      operation_id: crypto.randomUUID(),
      project_id: project,
      parent_id: folder,
      title: 'Observation log',
      message: 'Check the observation times',
      files: [
        {
          path: 'index.html',
          text: '<!doctype html><title>Observation log</title><h1>Orion</h1><p>Begin at 20:00 UTC.</p>',
        },
      ],
    })
    assert.equal(receipt.status, 'saved')
    assert.deepEqual(await call('get_operation', { operation_id: receipt.operation_id }), receipt)
  } finally {
    await close()
  }
  await page.setViewportSize({ width: 1180, height: 825 })
  await page.goto(receipt.version_url)
  await figure(
    page,
    'oauth/version',
    [
      page.getByText('Inactive', { exact: true }),
      page.locator('.version-detail > div').filter({ hasText: name }),
      page.locator('.version-audience'),
    ],
    ['right', 'left', 'left'],
  )
  const detail = '/submissions/' + receipt.submission_id + '/version'
  assert.equal((await api(detail)).can_activate, true)
  await click('Management menu')
  await click('Account and tokens')
  await page.setViewportSize({ width: 1000, height: 765 })
  const row = page.locator('.connection-row').filter({ hasText: name })
  const disconnect = button(row, 'Disconnect')
  await figure(page, 'oauth/connection', [row.locator('.grow'), disconnect], ['left', 'right'])
  await disconnect.click()
  await figure(page, 'oauth/disconnect', [button(dialog, 'Disconnect app')])
  await click('Disconnect app')
  await row.waitFor({ state: 'detached' })
  await checkRevoked(origin, token)
  assert.equal((await api(detail)).can_activate, false)
  await page.goto(receipt.version_url)
  await page.locator('.version-detail .notice.error').waitFor()
  assert.equal(await button(page, 'Activate').count(), 0)

  // Disable with an active grant so the confirmation shows the actual impact.
  await page.setViewportSize({ width: 900, height: 950 })
  const replacement = await authorize(context, client)
  await page.setViewportSize({ width: 1050, height: 730 })
  await page.goto('/admin/oauth')
  const app = page.locator('.client-row').filter({ hasText: name })
  await button(app, 'Disable').click()
  await dialog.getByText(/revokes 1 active connection/).waitFor()
  await figure(page, 'oauth/disable', [button(dialog, 'Disable client')])
  await click('Disable client')
  await button(app, 'Enable').waitFor()
  await checkRevoked(origin, replacement)
  await button(app, 'Enable').click()
  await click('Enable client')
  await button(app, 'Disable').waitFor()
  assert.equal((await api('/account/connections')).items.length, 0)
  await checkRevoked(origin, replacement)
}
