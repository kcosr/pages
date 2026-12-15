import test from 'node:test'
import assert from 'node:assert/strict'
import { normalized, sorted, encode, base64, decode, validate, digest, pack } from '../src/versions/files.ts'

test('reject ambiguous paths and validate the complete manifest', () => {
  const good = { path: 'index.html', size: 1 }
  for (const name of [
    '/secret.txt',
    './image.png',
    'a//b.css',
    'x/y/../a.js',
    '\\data.json',
    'x#test',
    '%2F.css',
    'C:/demo.html',
    '.env',
    'node_modules/index.js',
    'secret/Credentials.json',
    'project.zip',
  ]) {
    assert.throws(() => normalized(name), name)
  }
  assert.throws(() => validate([good, { path: 'file', size: 10 }, { path: 'file/a', size: 20 }]))
  assert.throws(() => validate([good, { path: 'e\u0301.css', size: 1 }, { path: 'é.css', size: 2 }]))
  assert.throws(() => validate([{ path: 'demo.html', size: 5 }]))
  assert.throws(() => validate([{ path: 'index.html', size: 10485761 }]))
  assert.throws(() => validate(new Array(257).fill(good)))
  assert.equal(normalized('e\u0301.css'), 'é.css')
})

test('sort paths in UTF-8 byte order including supplementary characters', () => {
  const names = ['💧.svg', '\uE000.svg', 'é.svg', 'a.svg']
  assert.deepEqual(
    sorted(names.map((path) => ({ path, size: 5 }))).map((f) => f.path),
    names.reverse(),
  )
})

test('inline package retains original bytes and encodes binary files', async () => {
  const bytes = encode('<p>こんにちは</p>')
  const image = new Uint8Array([0, 0xff, 1, 0xcc])
  const payload = await pack(
    [
      { path: 'index.html', size: bytes.length, bytes },
      { path: 'img/test.png', size: image.length, bytes: image },
    ],
    '',
    {},
    () => {},
  )
  assert.deepEqual(payload.files, [
    { path: 'img/test.png', data_base64: 'AP8BzA==' },
    { path: 'index.html', data_base64: base64(bytes) },
  ])
  assert.equal(decode(bytes), '<p>こんにちは</p>')
  assert.equal(await digest(encode('abc')), 'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad')
})
