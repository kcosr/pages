// Use the installed SDK's own lifecycle, transport, schema validation and request
// IDs. Only the connection settings and Pages tool arguments belong here.
import { strict as assert } from 'node:assert'
import { createRequire } from 'node:module'
import { createInterface } from 'node:readline'

const require = createRequire(new URL('../web/package.json', import.meta.url))
const { Client } = require('@modelcontextprotocol/sdk/client/index.js')
const { StreamableHTTPClientTransport } = require('@modelcontextprotocol/sdk/client/streamableHttp.js')

export async function openPagesMcp(origin, token) {
  const client = new Client({ name: 'pages-acceptance', version: '1.0' })
  const transport = new StreamableHTTPClientTransport(new URL('/mcp', origin), {
    requestInit: { headers: { Authorization: 'Bearer ' + token }, redirect: 'error' },
  })
  await client.connect(transport)
  const { tools } = await client.listTools()
  async function call(name, args = {}) {
    const result = await client.callTool({ name, arguments: args })
    assert(!result.isError, name + ' failed with ' + result.structuredContent?.error?.code)
    assert(result.structuredContent && result.content.some((c) => c.type === 'text'))
    return result.structuredContent
  }
  return { client, tools, call, close: () => client.close() }
}

async function verify() {
  const input = createInterface({ input: process.stdin, terminal: false })
  const lines = input[Symbol.asyncIterator]()
  const settings = JSON.parse((await lines.next()).value)
  assert.match(settings.origin, /^http:\/\/localhost:\d+$/)
  const { client, tools, call, close } = await openPagesMcp(settings.origin, settings.token)
  try {
    assert.equal(client.getServerVersion()?.name, 'pages')
    assert.equal(tools.length, 16)
    assert.equal(tools.find((t) => t.name === 'activate_version').annotations.destructiveHint, true)
    const project = (await call('list_projects')).items[0]
    assert.equal(project.id, settings.project)
    const first = '<h1>Stellarphotometry</h1>'
    const created = await call('create_page', {
      operation_id: crypto.randomUUID(),
      project_id: project.id,
      title: 'SDK observation notes',
      files: [{ path: 'index.html', text: first }],
    })
    assert.equal(created.status, 'saved')
    assert.equal(created.version_no, 1)
    assert.equal(created.active_version, null)
    assert.equal(created.activation_no, 0)
    assert.equal(created.can_activate, true)
    const page_id = created.page_id
    const firstActive = await call('activate_version', {
      operation_id: crypto.randomUUID(),
      page_id,
      version_no: 1,
      expected_activation: 0,
    })
    assert.equal(firstActive.status, 'active')
    assert.equal(firstActive.activation_no, 1)
    const hits = await call('search_pages', { q: 'Stellarphotometry', include_text: true })
    assert.deepEqual(
      hits.items.map((item) => item.id),
      [page_id],
    )
    const source = await call('read_page_files', { page_id, path: 'index.html', version_no: 1 })
    assert.equal(Buffer.from(source.data_base64, 'base64').toString(), first)
    const updated = '<h1>Galacticspectroscopy</h1>'
    const operation_id = crypto.randomUUID()
    const saved = await call('create_version', {
      operation_id,
      page_id,
      expected_active_version: 1,
      files: [{ path: 'index.html', text: updated }],
    })
    assert.equal(saved.status, 'saved')
    assert.equal(saved.active_version, 1)
    assert.equal(saved.version_no, 2)
    const submission_id = saved.submission_id
    assert.equal((await call('get_submission', { submission_id })).status, 'saved')
    assert.equal((await call('get_page', { page_id })).active_version, 1)
    const inactive = await call('read_page_files', { page_id, path: 'index.html', version_no: 2 })
    assert.equal(Buffer.from(inactive.data_base64, 'base64').toString(), updated)
    const versions = await call('list_versions', { page_id })
    assert.deepEqual(
      versions.items.map((item) => item.status),
      ['saved', 'active'],
    )
    const active = await call('activate_version', {
      operation_id: crypto.randomUUID(),
      page_id,
      version_no: 2,
      expected_activation: saved.activation_no,
    })
    assert.equal(active.status, 'active')
    assert.equal(active.activation_no, 2)
    assert.equal((await call('get_submission', { submission_id })).status, 'active')
    assert.equal((await call('get_page', { page_id })).active_version, 2)
    assert.deepEqual(await call('get_operation', { operation_id }), saved)
    assert.deepEqual((await call('search_pages', { q: 'Stellarphotometry', include_text: true })).items, [])
  } finally {
    input.close()
    await close()
  }
}

if (import.meta.main) await verify()
