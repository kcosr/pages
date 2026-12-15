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
    assert(result.structuredContent && result.content.some(c => c.type === 'text'))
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
    assert.equal(tools.length, 17)
    assert.deepEqual(await call('check_connection', { token_id: settings.token_id }), { verified: true, ingress: 'direct' })
    const project = (await call('list_projects')).items[0]
    assert.equal(project.id, settings.project)
    const first = '<h1>Stellarphotometry</h1>'
    const created = await call('create_page', {
      operation_id: crypto.randomUUID(), project_id: project.id,
      title: 'SDK observation notes', files: [{ path: 'index.html', text: first }],
    })
    assert.equal(created.status, 'published')
    assert.equal(created.published_revision, 1)
    const page_id = created.page_id
    const hits = await call('search_pages', { q: 'Stellarphotometry', include_text: true })
    assert.deepEqual(hits.items.map(item => item.id), [page_id])
    const source = await call('read_page_files', { page_id, path: 'index.html', revision: 1 })
    assert.equal(Buffer.from(source.data_base64, 'base64').toString(), first)
    const updated = '<h1>Galacticspectroscopy</h1>'
    const operation_id = crypto.randomUUID()
    const proposal = await call('update_page', {
      operation_id, page_id, expected_revision: 1, files: [{ path: 'index.html', text: updated }],
    })
    assert.equal(proposal.status, 'pending')
    assert.equal(proposal.live_revision, 1)
    const submission_id = proposal.submission_id
    assert.equal((await call('get_submission', { submission_id })).status, 'pending')
    assert.equal((await call('get_page', { page_id })).live_no, 1)
    // Wait for a real browser-session decision at the HTTP boundary.
    console.log(submission_id)
    assert.equal((await lines.next()).value, 'decided')
    const status = await call('get_submission', { submission_id })
    assert.equal(status.status, 'published')
    assert.equal(status.published_revision, 2)
    assert.deepEqual(await call('get_operation', { operation_id }), proposal)
    const live = await call('read_page_files', { page_id, path: 'index.html', revision: 2 })
    assert.equal(Buffer.from(live.data_base64, 'base64').toString(), updated)
    assert.deepEqual((await call('search_pages', { q: 'Stellarphotometry', include_text: true })).items, [])
  } finally {
    input.close()
    await close()
  }
}

if (import.meta.main) await verify()
