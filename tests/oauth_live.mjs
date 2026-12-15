// Real loopback redirect, browser authorization and the installed MCP SDK.
// Passwords arrive over stdin. Never print a callback, code, token or secret.
import { strict as assert } from 'node:assert'
import { createHash, randomUUID } from 'node:crypto'
import { once } from 'node:events'
import { readFileSync } from 'node:fs'
import { createServer } from 'node:http'
import { createRequire } from 'node:module'

const require = createRequire(new URL('../web/package.json', import.meta.url))
const { chromium, expect } = require('@playwright/test')
const { Client } = require('@modelcontextprotocol/sdk/client/index.js')
const {
  StreamableHTTPClientTransport,
  StreamableHTTPError,
} = require('@modelcontextprotocol/sdk/client/streamableHttp.js')
const {
  auth,
  UnauthorizedError,
  refreshAuthorization,
  extractWWWAuthenticateParams,
} = require('@modelcontextprotocol/sdk/client/auth.js')
const { InvalidGrantError } = require('@modelcontextprotocol/sdk/server/auth/errors.js')
const {
  InMemoryOAuthClientProvider,
} = require('@modelcontextprotocol/sdk/examples/client/simpleOAuthClientProvider.js')

const { origin, adminPassword, readerPassword, personal, shared } = JSON.parse(readFileSync(0, 'utf8'))
assert.match(origin, /^http:\/\/localhost:\d+$/)
const resource = new URL('/mcp', origin)
const rest = new URL('/api/v1', origin)
let stage = 'loopback callback'
const responses = new Map()
const receiver = createServer((req, res) => {
  res.setHeader('Cache-Control', 'no-store')
  const url = new URL(req.url, callback)
  if (
    req.method !== 'GET' ||
    req.headers.host !== callback.host ||
    req.headers.cookie ||
    req.headers.authorization
  ) {
    res.writeHead(400).end()
  } else if (url.pathname === callback.pathname) {
    const state = url.searchParams.get('state')
    if (req.headers.referer || url.searchParams.getAll('state').length !== 1 || responses.get(state) !== null) {
      return res.writeHead(400).end()
    }
    responses.set(state, url.searchParams)
    res.writeHead(303, { Location: '/complete' }).end()
  } else if (url.pathname === '/complete') {
    res.writeHead(200, { 'Content-Type': 'text/plain' }).end('Done')
  } else res.writeHead(404).end()
})
receiver.listen(0, '127.0.0.1')
await once(receiver, 'listening')
const callback = new URL('http://127.0.0.1:' + receiver.address().port + '/callback')

const button = (root, name) => root.getByRole('button', { name, exact: true })
const checkbox = (root, name) => root.getByRole('checkbox', { name, exact: true })
const client = () => new Client({ name: 'pages-oauth-acceptance', version: '1.0' })

async function newPage(browser) {
  const page = await browser.newPage({ baseURL: origin, reducedMotion: 'reduce' })
  page.setDefaultTimeout(10_000)
  await page.route('**/*', (route) =>
    [origin, callback.origin].includes(new URL(route.request().url()).origin) ? route.continue() : route.abort(),
  )
  return page
}

async function signIn(page, login, password) {
  await page.getByLabel('Username').fill(login)
  await page.getByLabel('Password').fill(password)
  await button(page, 'Sign in').click()
}

async function get(page, path) {
  const response = await page.request.get(origin + '/api/v1/' + path)
  assert.equal(response.status(), 200)
  return response.json()
}

async function register(page, name, confidential) {
  stage = 'register ' + name
  await button(page, 'Register client').click()
  const dialog = page.getByRole('dialog')
  await dialog.getByLabel('Client name').fill(name)
  await dialog.getByLabel('Client type').selectOption(confidential ? 'confidential' : 'public')
  await dialog.getByLabel('Redirect URI').fill(callback.href)
  await expect(checkbox(dialog, 'Browse folders and titles')).toBeChecked()
  if (confidential) {
    await checkbox(dialog, 'Save versions').check()
    await checkbox(dialog, 'Activate own versions').check()
  }
  await button(dialog, 'Register client').click()
  const info = { client_id: await dialog.getByLabel('Client ID', { exact: true }).inputValue() }
  const secret = dialog.getByLabel('Client secret', { exact: true })
  if (confidential) {
    info.client_secret = await secret.inputValue()
    assert(info.client_secret)
  } else await expect(secret).toHaveCount(0)
  await button(dialog, 'Done').click()
  await expect(page.locator('.client-row').filter({ hasText: name })).toContainText(info.client_id)
  const registered = (await get(page, 'admin/oauth/clients')).items.find((c) => c.client_id === info.client_id)
  const scopes = confidential ? ['browse', 'submit', 'activate'] : ['browse']
  assert.deepEqual(registered.scopes, scopes)
  assert.equal(registered.redirect_uri, callback.href)
  assert(!('client_secret' in registered))
  return { name, info, scopes }
}

async function authorize(page, registration, decision, { login = false, admin = false, target = resource } = {}) {
  const { name, info, scopes } = registration
  stage = name + ' discovery'
  let redirect, discovery
  const state = randomUUID()
  const provider = new InMemoryOAuthClientProvider(
    callback.href,
    {
      client_name: name,
      redirect_uris: [callback.href],
      grant_types: ['authorization_code', 'refresh_token'],
      response_types: ['code'],
      scope: scopes.join(' '),
      token_endpoint_auth_method: info.client_secret ? 'client_secret_basic' : 'none',
    },
    (url) => {
      redirect = url
    },
  )
  provider.saveClientInformation(info)
  provider.state = () => state
  provider.saveDiscoveryState = (value) => {
    discovery = value
  }
  provider.discoveryState = () => discovery

  // Drive discovery from each resource's real challenge.
  let transport
  if (target === resource) {
    transport = new StreamableHTTPClientTransport(resource, { authProvider: provider })
    await assert.rejects(client().connect(transport), UnauthorizedError)
  } else {
    const challenge = await fetch(rest.href + '/projects')
    assert.equal(challenge.status, 401)
    const { resourceMetadataUrl } = extractWWWAuthenticateParams(challenge)
    assert.equal(await auth(provider, { serverUrl: target, resourceMetadataUrl }), 'REDIRECT')
  }
  assert.equal(discovery.resourceMetadataUrl, origin + '/.well-known/oauth-protected-resource' + target.pathname)
  assert.equal(discovery.resourceMetadata.resource, target.href)
  assert.equal(discovery.authorizationServerMetadata.issuer, origin)
  assert(!discovery.authorizationServerMetadata.registration_endpoint)
  assert.equal(redirect.origin + redirect.pathname, origin + '/oauth/authorize')
  const query = redirect.searchParams
  assert.equal(query.get('resource'), target.href)
  assert.equal(query.get('scope'), scopes.join(' '))
  assert.equal(query.get('state'), state)
  assert.equal(query.get('code_challenge_method'), 'S256')
  assert.equal(
    query.get('code_challenge'),
    createHash('sha256').update(provider.codeVerifier()).digest('base64url'),
  )
  assert(!query.has('client_secret') && !query.has('code_verifier'))

  responses.set(state, null)
  stage = name + ' browser consent'
  await page.goto(redirect.href)
  if (login) await signIn(page, 'mira', readerPassword)
  await expect(page.getByRole('heading', { name: 'Connect ' + name + ' to Pages?' })).toBeVisible()
  await expect(page.getByText(admin ? 'Ada' : 'Mira Chen', { exact: true })).toBeVisible()
  await expect(page.getByText(callback.href, { exact: true })).toBeVisible()
  await expect(page.getByText(target.href, { exact: true })).toBeVisible()
  const permissions = page.getByRole('group', { name: 'Permissions' })
  await expect(permissions.getByRole('listitem')).toHaveText(
    scopes.map(
      (scope) =>
        ({
          browse: 'Browse folders and titles',
          submit: 'Save versions',
          activate: 'Activate own versions',
        })[scope],
    ),
  )
  await expect(checkbox(page, 'My pages')).toBeChecked()
  if (admin) await expect(checkbox(page, 'Observatory')).toHaveCount(0)
  else await expect(checkbox(page, 'Observatory')).not.toBeChecked()
  if (decision === shared) {
    await checkbox(page, 'My pages').uncheck()
    await expect(button(page, 'Allow access')).toBeDisabled()
    await checkbox(page, 'Observatory').check()
  }
  stage = name + ' callback'
  await button(page, decision ? 'Allow access' : 'Deny access').click()
  await page.waitForURL(callback.origin + '/complete')
  const result = responses.get(state)
  responses.delete(state)
  assert(result)
  assert.deepEqual(result.getAll('iss'), [origin])
  assert(!result.has('access_token') && !result.has('refresh_token') && !result.has('client_secret'))
  if (!decision) {
    assert.equal(result.get('error'), 'access_denied')
    assert(!result.has('code'))
    assert.deepEqual((await get(page, 'account/connections')).items, [])
    return
  }
  assert(result.getAll('code').length === 1 && result.get('code') && !result.has('error'))
  stage = name + ' SDK code exchange'
  if (transport) await transport.finishAuth(result.get('code'))
  else
    assert.equal(await auth(provider, { serverUrl: target, authorizationCode: result.get('code') }), 'AUTHORIZED')
  assert.equal(provider.tokens().token_type.toLowerCase(), 'bearer')
  assert.equal(provider.tokens().expires_in, 900)
  assert(provider.tokens().access_token && provider.tokens().refresh_token)
  assert.equal(provider.tokens().scope, scopes.join(' '))
  const items = (await get(page, 'account/connections')).items.filter((item) => item.resource === target.href)
  assert.equal(items.length, 1)
  assert.equal(items[0].client_id, info.client_id)
  assert.deepEqual(items[0].scopes, scopes)
  assert.equal(items[0].resource, target.href)
  assert.deepEqual(items[0].project_ids, [decision])
  return provider
}

async function useGrant(provider, project, check) {
  stage = provider.clientMetadata.client_name + ' MCP calls'
  const sdk = client()
  await sdk.connect(new StreamableHTTPClientTransport(resource, { authProvider: provider }))
  try {
    assert.equal(sdk.getServerVersion().name, 'pages')
    const { tools } = await sdk.listTools()
    const visible = new Set(tools.map((t) => t.name))
    assert(visible.has('list_projects'))
    assert(!visible.has('read_page_files') && !visible.has('create_folder'))
    assert.equal(visible.has('create_page'), provider.clientMetadata.scope.includes('submit'))
    assert.equal(visible.has('create_version'), provider.clientMetadata.scope.includes('submit'))
    assert.equal(visible.has('activate_version'), provider.clientMetadata.scope.includes('activate'))
    const projects = await sdk.callTool({ name: 'list_projects', arguments: {} })
    assert(!projects.isError)
    assert.deepEqual(
      projects.structuredContent.items.map((p) => p.id),
      [project],
    )
    // Both projects belong to the same user. A known ID outside the selected
    // project must still fail even when the list alone hid it correctly.
    const outside = await sdk.callTool({
      name: 'list_items',
      arguments: { project_id: project === personal ? shared : personal },
    })
    assert(outside.isError)
    assert.equal(outside.structuredContent.error.status, 404)
    return await check?.(sdk)
  } finally {
    await sdk.close()
  }
}

async function call(sdk, name, args) {
  const result = await sdk.callTool({ name, arguments: args })
  assert(!result.isError)
  return result.structuredContent
}

async function apiStatus(provider, path, body) {
  const response = await fetch(rest.href + path, {
    method: body ? 'POST' : 'GET',
    headers: { Authorization: 'Bearer ' + provider.tokens().access_token, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
    redirect: 'error',
  })
  return response.status
}

async function versionWorkflow(member, sdk, writer, api) {
  stage = 'MCP saves a first version under the default human-only policy'
  const created = await call(sdk, 'create_page', {
    operation_id: randomUUID(),
    project_id: personal,
    title: 'Observation notes',
    files: [{ path: 'index.html', text: '<h1>First observation</h1>' }],
  })
  const page_id = created.page_id
  assert.equal(created.status, 'saved')
  assert.equal(created.active_version, null)
  assert.equal(created.activation_no, 0)
  assert.equal(created.can_activate, false)
  const initial = { page_id, version_no: 1, expected_activation: 0 }
  const blocked = await sdk.callTool({
    name: 'activate_version',
    arguments: { ...initial, operation_id: randomUUID() },
  })
  assert(blocked.isError)
  assert.equal(blocked.structuredContent.error.code, 'activation_denied')

  stage = 'owner enables agent activation for the personal project'
  const policyPath = 'projects/' + personal + '/activation-policy'
  const policy = await get(member, policyPath)
  assert.equal(policy.effective, 'human')
  const { csrf_token } = await get(member, 'session')
  const permission = await member.request.put(rest.href + '/' + policyPath, {
    headers: { Origin: origin, 'X-CSRF-Token': csrf_token },
    data: { operation_id: randomUUID(), access_version: policy.access_version, policy: 'allow' },
  })
  assert.equal(permission.status(), 200)
  assert.equal((await permission.json()).effective, 'allow')
  assert.equal((await call(sdk, 'get_submission', { submission_id: created.submission_id })).can_activate, true)
  const first = await call(sdk, 'activate_version', { ...initial, operation_id: randomUUID() })
  assert.equal(first.status, 'active')
  assert.equal(first.active_version, 1)

  stage = 'MCP saves version 2 while version 1 remains active'
  const saved = await call(sdk, 'create_version', {
    operation_id: randomUUID(),
    page_id,
    expected_active_version: 1,
    files: [{ path: 'index.html', text: '<h1>Second observation</h1>' }],
  })
  assert.equal(saved.status, 'saved')
  assert.equal(saved.active_version, 1)
  const submission_id = saved.submission_id
  const path = '/pages/' + page_id + '/activations'
  const body = { operation_id: randomUUID(), version_no: 2, expected_activation: saved.activation_no }
  stage = 'the MCP resource and a different OAuth grant cannot activate through REST'
  assert.equal(await apiStatus(writer, '/pages/' + page_id), 401)
  assert.equal(await apiStatus(writer, path, body), 401)
  assert.equal(await apiStatus(api, '/pages/' + page_id), 200)
  assert.equal(await apiStatus(api, path, body), 403)
  assert.equal((await call(sdk, 'get_submission', { submission_id })).status, 'saved')
  assert.equal((await call(sdk, 'get_page', { page_id })).active_version, 1)
  stage = 'the creating OAuth grant explicitly activates version 2'
  const active = await call(sdk, 'activate_version', { ...body, operation_id: randomUUID(), page_id })
  assert.equal(active.status, 'active')
  assert.equal(active.activation_no, 2)
  assert.equal(active.manifest_hash, saved.manifest_hash)
  assert.equal((await call(sdk, 'get_submission', { submission_id })).status, 'active')
  assert.equal((await call(sdk, 'get_page', { page_id })).active_version, 2)
  return page_id
}

async function rotate(provider, project) {
  stage = provider.clientMetadata.client_name + ' SDK refresh'
  const before = provider.tokens()
  assert.equal(await auth(provider, { serverUrl: resource }), 'AUTHORIZED')
  const after = provider.tokens()
  assert(after.access_token && after.access_token !== before.access_token)
  assert(after.refresh_token && after.refresh_token !== before.refresh_token)
  assert.equal(after.scope, before.scope)
  await assertAccessDenied(before.access_token)
  await useGrant(provider, project)
}

async function assertAccessDenied(token) {
  // No auth provider here, so the SDK cannot silently reauthorize.
  const transport = new StreamableHTTPClientTransport(resource, {
    requestInit: { headers: { Authorization: 'Bearer ' + token } },
  })
  await assert.rejects(client().connect(transport), (e) => e instanceof StreamableHTTPError && e.code === 401)
}

async function assertRevoked(provider) {
  stage = provider.clientMetadata.client_name + ' revoked credentials'
  await assertAccessDenied(provider.tokens().access_token)
  await assert.rejects(
    refreshAuthorization(origin, {
      metadata: provider.discoveryState().authorizationServerMetadata,
      clientInformation: provider.clientInformation(),
      refreshToken: provider.tokens().refresh_token,
      resource,
    }),
    InvalidGrantError,
  )
}

async function exercise(browser) {
  const admin = await newPage(browser)
  stage = 'administrator sign-in'
  await admin.goto('/admin/oauth')
  await signIn(admin, 'ada', adminPassword)
  await expect(admin.getByRole('heading', { name: 'OAuth clients' })).toBeVisible()
  assert.equal((await get(admin, 'session')).allow_api_tokens, false)
  const reader = await register(admin, 'Night sky reader', false)
  const assistant = await register(admin, 'Observation assistant', true)

  const denied = await newPage(browser)
  await authorize(denied, reader, null, { login: true })
  await denied.context().close()
  const member = await newPage(browser)
  const app = await authorize(member, reader, shared, { login: true })
  await useGrant(app, shared)
  await rotate(app, shared)

  stage = 'account disconnect'
  await member.goto('/account')
  const row = member.locator('.connection-row').filter({ hasText: reader.name })
  await expect(row).toContainText('Observatory')
  await expect(row).not.toContainText('My pages')
  await button(row, 'Disconnect').click()
  await button(member.getByRole('dialog'), 'Disconnect app').click()
  await expect(member.getByText(/^No connected apps/)).toBeVisible()
  await assertRevoked(app)

  // Existing sign-in, confidential client, default personal project.
  const writer = await authorize(member, assistant, personal)
  const api = await authorize(member, assistant, personal, { target: rest })
  const page_id = await useGrant(writer, personal, (sdk) => versionWorkflow(member, sdk, writer, api))
  await rotate(writer, personal)

  // The same confidential client has independent grants for two people.
  const own = (await get(admin, 'session')).project_id
  const otherApi = await authorize(admin, assistant, own, { admin: true, target: rest })
  stage = 'second user cannot open the private page'
  assert.equal(await apiStatus(api, '/pages/' + page_id), 200)
  assert.equal(await apiStatus(otherApi, '/projects'), 200)
  assert.equal(await apiStatus(otherApi, '/pages/' + page_id), 404)
  assert.equal((await admin.request.get(rest.href + '/pages/' + page_id)).status(), 404)

  stage = 'OAuth revocation endpoint'
  const { client_id, client_secret } = assistant.info
  const endpoint = writer.discoveryState().authorizationServerMetadata.revocation_endpoint
  assert.equal(endpoint, origin + '/oauth/revoke')
  for (const provider of [writer, api, otherApi]) {
    const revoked = await fetch(endpoint, {
      method: 'POST',
      redirect: 'error',
      headers: { Authorization: 'Basic ' + Buffer.from(client_id + ':' + client_secret).toString('base64') },
      body: new URLSearchParams({ token: provider.tokens().refresh_token, token_type_hint: 'refresh_token' }),
    })
    assert.equal(revoked.status, 200)
  }
  await assertRevoked(writer)
  assert.equal(await apiStatus(api, '/pages/' + page_id), 401)
  assert.deepEqual((await get(member, 'account/connections')).items, [])

  const renewed = await authorize(admin, reader, own, { admin: true })
  await useGrant(renewed, own, async (sdk) => {
    const denied = await sdk.callTool({ name: 'get_page', arguments: { page_id } })
    assert(denied.isError)
    assert.equal(denied.structuredContent.error.status, 404)
  })
  stage = 'administrator disables and re-enables a connected client'
  await admin.goto('/admin/oauth')
  const registered = admin.locator('.client-row').filter({ hasText: reader.name })
  await expect(registered).toContainText('1 active connection')
  await button(registered, 'Disable').click()
  await button(admin.getByRole('dialog'), 'Disable client').click()
  await button(registered, 'Enable').click()
  await button(admin.getByRole('dialog'), 'Enable client').click()
  await expect(registered).toContainText('0 active connections')
  await assertRevoked(renewed)
}

let browser
try {
  stage = 'Chromium launch'
  browser = await chromium.launch()
  await exercise(browser)
} catch (error) {
  const location = error.stack?.match(/oauth_live\.mjs:\d+:\d+/)?.[0]
  const failure = error.message.includes("Structured content does not match the tool's output schema")
    ? 'MCP response does not match the advertised schema'
    : error.name
  console.error('OAuth check failed during', stage, failure, location)
  process.exitCode = 1
} finally {
  await browser?.close()
  receiver.close()
  receiver.closeAllConnections()
}
