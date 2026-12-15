import test from 'node:test'
import assert from 'node:assert/strict'
import { query, microsoftStart } from '../src/app/api.ts'
import { callAgent } from '../src/agent-contracts.ts'

test('nullable scopes and network parameters', () => {
  assert.equal(
    query('/search', { q: 'two words & ?', include_text: false, offset: 0, cursor: null }),
    '/search?q=two+words+%26+%3F&include_text=false&offset=0',
  )
  assert.equal(microsoftStart('/versions/234'), '/auth/microsoft/start?return_to=%2Fversions%2F234')
})

test('generated operations separate path, query and body', async () => {
  await callAgent(
    async (method, path, body) => {
      assert.equal(method, 'GET')
      assert.equal(path, '/pages/abc/files?path=folder%2Fdata.json&version_no=2')
      assert.equal(body, undefined)
    },
    'read_page_files',
    { page_id: 'abc', path: 'folder/data.json', version_no: 2 },
  )
})
