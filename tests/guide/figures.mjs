// Share the actual Markdown figure inventory between the offline check and
// the browser. Some workflows build paths dynamically or use multiple tabs.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { tasks } from './tasks.mjs'

export const root = fileURLToPath(new URL('../../', import.meta.url))
export const requireWeb = createRequire(resolve(root, 'web/package.json'))
const { PNG } = requireWeb('pngjs')
const markdown = requireWeb('unified')
  .unified()
  .use(requireWeb('remark-parse').default)
  .use(requireWeb('remark-gfm').default)
export const { toString: plain } = requireWeb('mdast-util-to-string')

export function readDocument(file) {
  return markdown.parse(readFileSync(resolve(root, file), 'utf8'))
}

function captionCount(text, name) {
  // Accept both "1. Choose ... 2. Check ..." and "Choose (1) and check (2)".
  // Other figures refer to the numbered instructions immediately above them.
  let count = 0
  for (const m of text.matchAll(/\((\d+)(?:(–|-| and )(\d+))?\)|(?:^|\s)(\d+)\.\s+/gu)) {
    const start = Number(m[1] ?? m[4])
    const end = Number(m[3] ?? start)
    assert(start === count + 1 && Number.isSafeInteger(end) && end >= start, 'Out-of-order callouts in ' + name)
    if (m[2] === ' and ') assert.equal(end, start + 1, 'Missing callout in ' + name)
    count = end
  }
  return count || undefined
}

export function articleFigures(id, doc) {
  assert(Object.hasOwn(tasks, id), 'Unknown article ' + id)
  doc ??= readDocument('docs/guide/' + id + '.md')
  const expected = new Map()
  for (const [i, paragraph] of doc.children.entries()) {
    if (paragraph.type !== 'paragraph' || !paragraph.children.some((c) => c.type === 'image')) continue
    const [image, ...tail] = paragraph.children.filter((c) => c.type !== 'text' || c.value.trim())
    assert(
      image?.type === 'image' && image.alt?.trim().length > 24,
      'Missing figure or descriptive alt text in ' + id,
    )
    const name = /^images\/([a-z0-9_-]+\/[a-z0-9_-]+)\.png$/.exec(image.url)?.[1]
    assert(
      name?.startsWith(id + '/') && !expected.has(name),
      'Unexpected or duplicate figure ' + image.url + ' in ' + id,
    )
    const next = doc.children[i + 1]
    const parts = tail.length ? tail : next?.type === 'paragraph' ? next.children : []
    assert(parts.length === 1 && parts[0].type === 'emphasis', 'Expected an italic caption after ' + name)
    const caption = plain(parts[0]).trim()
    assert(caption.length > 16 && caption !== image.alt, 'Add a useful caption for ' + name)
    expected.set(name, { path: resolve(root, 'docs/guide', image.url), count: captionCount(caption, name) })
  }
  assert(expected.size, 'No figures in ' + id)
  return expected
}

// Chromium writes RGB PNGs without metadata. Allow only image data. This also
// rejects EXIF, profiles, compressed comments and data after the end marker.
export function inspectPng(data, name) {
  assert(data.subarray(0, 8).equals(Buffer.from('89504e470d0a1a0a', 'hex')), 'Bad PNG signature in ' + name)
  let offset = 8,
    header = false,
    pixels = false,
    end = false
  while (offset < data.length) {
    assert(!end && offset + 12 <= data.length, 'Trailing or truncated data in ' + name)
    const length = data.readUInt32BE(offset)
    const type = data.toString('latin1', offset + 4, offset + 8)
    assert(offset + length + 12 <= data.length, 'Invalid chunk length in ' + name)
    if (type === 'IHDR' && !header && length === 13) header = true
    else if (type === 'IDAT' && header) pixels = true
    else if (type === 'IEND' && pixels && length === 0) end = true
    else assert.fail('Unexpected PNG metadata or invalid chunk in ' + name)
    offset += length + 12
  }
  assert(end, 'Incomplete PNG in ' + name)
  const width = data.readUInt32BE(16),
    height = data.readUInt32BE(20)
  assert(width > 300 && height > 200 && width * height <= 16_000_000, 'Invalid screenshot dimensions for ' + name)
  return PNG.sync.read(data, { checkCRC: true })
}

// Count the connected regions of solid badge ink. The white digits and
// antialiased edge leave about 440 pixels in each 26px diameter marker.
export function calloutCount({ width, data }, name) {
  const ink = new Uint8Array(data.length / 4)
  for (let i = 0; i < data.length; i += 4) {
    if (data[i] === 161 && data[i + 1] === 43 && data[i + 2] === 10 && data[i + 3] === 255) {
      ink[i / 4] = 1
    }
  }
  let count = 0
  for (let start = 0; start < ink.length; start++) {
    if (!ink[start]) continue
    const todo = [start]
    ink[start] = 0
    let size = 0
    while (todo.length) {
      assert(++size <= 510, 'Overlapping marker in ' + name)
      const p = todo.pop()
      for (const neighbor of [p - 1, p + 1, p - width, p + width]) {
        if (!ink[neighbor]) continue
        ink[neighbor] = 0
        todo.push(neighbor)
      }
    }
    if (size < 90) continue
    assert(size >= 330, 'Clipped marker in ' + name)
    count++
  }
  assert(count > 0, 'Missing callouts in ' + name)
  return count
}
