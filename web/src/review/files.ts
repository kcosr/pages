import { callAgent } from '../agent-contracts.ts'
import { get, mutate, upload } from '../app/api.ts'

export type FileMeta = { path: string; size: number; sha256: string; media_type: string }
export type Package = { files: FileMeta[]; manifest_hash: string }
export type Source = {
  path: string
  size: number
  media_type?: string
  sha256?: string
  original?: string
  bytes?: Uint8Array<ArrayBuffer>
}
export type FilePart = { data_base64: string; offset: number; next_offset: number | null; sha256: string }
const encoder = new TextEncoder()
export const encode = (value: string) => encoder.encode(value)
export const decode = (bytes: Uint8Array) =>
  new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(bytes)
export const textual = (path: string) => /\.(html?|css|m?js|json|txt|md|svg|csv|vtt)$/i.test(path)
export function rasterType(path: string) {
  const extension = /\.(png|gif|jpe?g|webp|avif|ico)$/i.exec(path)?.[1]?.toLowerCase()
  if (!extension) return
  if (extension === 'ico') return 'image/x-icon'
  return 'image/' + (extension === 'jpg' ? 'jpeg' : extension)
}
const sensitive =
  /^(id_rsa|id_ed25519|credentials(?:\.json)?|service[-_]account\.json|secrets\.json|auth\.json|tokens?\.json|node_modules|client_secret\.json|client_secret_.*)$/i
export function normalized(path: string) {
  const name = path.normalize('NFC')
  if (
    name.split('/').some((part) => !part || part.startsWith('.') || part.endsWith('.') || part.trim() !== part) ||
    /[\\:?#%\p{Cc}]/u.test(name) ||
    encode(name).length > 512
  ) {
    throw new Error('Choose a relative file path without hidden files, extra spaces or URL characters.')
  }
  if (name.split('/').some((part) => sensitive.test(part)))
    throw new Error('Remove credentials, secrets and dependency folders before publishing.')
  if (!(textual(name) || rasterType(name) || /\.(woff2?|ttf|otf|mp3|wav|ogg|mp4|webm)$/i.test(name)))
    throw new Error('Unsupported file type for ' + name + '. Use a static page asset.')
  return name
}
export function validate(files: Source[]) {
  if (!files.some((f) => f.path === 'index.html')) throw new Error('Keep index.html in this package.')
  if (files.length > 256 || files.reduce((n, f) => n + f.size, 0) > 25 * 1024 * 1024)
    throw new Error('Packages can contain up to 256 files and 25 MiB.')
  const paths = new Set<string>()
  for (const f of files) {
    const name = normalized(f.path)
    if (paths.has(name)) throw new Error('A file already uses ' + name + '.')
    if (f.size > 10 * 1024 * 1024) throw new Error('Files can be up to 10 MiB each.')
    paths.add(name)
  }
  for (const path of paths) {
    const parts = path.split('/')
    while (parts.length > 1) {
      parts.pop()
      if (paths.has(parts.join('/'))) throw new Error('A file and directory cannot have the same name.')
    }
  }
}

function comparePath(a: Source, b: Source) {
  const first = encode(a.path),
    second = encode(b.path)
  for (let i = 0; i < Math.min(first.length, second.length); i++) {
    const d = first[i]! - second[i]!
    if (d) return d
  }
  return first.length - second.length
}
export function sorted(files: Source[]) {
  return [...files].sort(comparePath)
}

export async function digest(bytes: Uint8Array<ArrayBuffer>) {
  const result = await crypto.subtle.digest('SHA-256', bytes)
  return Array.from(new Uint8Array(result), (byte) => byte.toString(16).padStart(2, '0')).join('')
}

export function base64(bytes: Uint8Array) {
  let raw = ''
  for (let i = 0; i < bytes.length; i += 8192) raw += String.fromCharCode(...bytes.subarray(i, i + 8192))
  return btoa(raw)
}

export async function loadFile(url: string, file: Source): Promise<Uint8Array<ArrayBuffer>> {
  if (file.bytes) return file.bytes
  const result = new Uint8Array(file.size)
  let offset = 0
  do {
    const params = new URLSearchParams({ path: file.original ?? file.path, offset: String(offset) })
    const part = await get<FilePart>(url + (url.includes('?') ? '&' : '?') + params)
    const slice = Uint8Array.from(atob(part.data_base64), (c) => c.charCodeAt(0))
    if (
      part.offset !== offset ||
      (part.next_offset !== null && (!slice.length || part.next_offset !== offset + slice.length))
    ) {
      throw new Error('The server returned an incomplete file. Try opening it again.')
    }
    result.set(slice, offset)
    offset += slice.length
    if (part.next_offset === null) break
  } while (offset < file.size)
  if (offset !== file.size || (file.sha256 && (await digest(result)) !== file.sha256))
    throw new Error('The file did not match its manifest.')
  return result
}

const api = (method: string, path: string, body?: unknown) => {
  if (method !== 'POST' || !body || typeof body !== 'object') throw new Error('Unexpected upload route.')
  return mutate(path, body)
}
export async function pack(
  files: Source[],
  url: string,
  destination: { target_page_id?: string; project_id?: string | null; parent_id?: string | null },
  progress: (text: string) => void,
) {
  validate(files)
  const payload = []
  for (const file of sorted(files)) {
    progress('Reading ' + file.path)
    const bytes = await loadFile(url, file)
    payload.push({ path: file.path, size: bytes.length, bytes })
  }
  if (payload.reduce((n, f) => n + f.size, 0) <= 49152)
    return { files: payload.map((f) => ({ path: f.path, data_base64: base64(f.bytes) })) }
  progress('Checking the package')
  const manifest = await Promise.all(
    payload.map(async ({ path, size, bytes }) => ({ path, size, sha256: await digest(bytes) })),
  )
  const { upload_id } = await callAgent(api, 'start_upload', {
    operation_id: crypto.randomUUID(),
    manifest,
    ...destination,
  })
  progress('Uploading files')
  await upload(upload_id, new Blob(payload.map((f) => f.bytes)))
  await callAgent(api, 'seal_upload', { operation_id: crypto.randomUUID(), upload_id })
  return { upload_id }
}
