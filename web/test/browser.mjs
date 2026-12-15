// End-to-end sandbox acceptance suite. The Rust harness owns the disposable
// service and database. Traffic and probes are confined to loopback.
import { createServer } from 'node:https'
import { request } from 'node:http'
import { once } from 'node:events'
import { execFileSync } from 'node:child_process'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { strict as assert } from 'node:assert'
import { chromium, firefox, webkit, expect } from '@playwright/test'

const {
  PAGES_GUIDE_ORIGIN: origin,
  PAGES_FIXTURE_CONTENT: content,
  PAGES_WEB_UPSTREAM: webListener,
  PAGES_CONTENT_UPSTREAM: contentListener,
  PAGES_FIXTURE_LOGIN: owner,
  PAGES_FIXTURE_PASSWORD: password,
  PAGES_FIXTURE_PROJECT: project,
  PAGES_PROXY_KEY: proxyKey,
  PAGES_TOKEN: agent,
  PAGES_FIXTURE_TMP: tmp,
} = process.env
assert.equal(process.env.PAGES_UI_SCENARIO, 'browser')
assert.equal(new URL(origin).hostname, 'localhost')
assert.equal(new URL(content).hostname, '127.0.0.1')
assert(tmp && proxyKey && agent && password && project)

const engines = { chromium, firefox, webkit }
const names = (process.env.PAGES_BROWSER_ENGINES || 'chromium').split(',')
assert(names.every((name) => Object.hasOwn(engines, name)))
const key = join(tmp, 'local-key.pem'),
  cert = join(tmp, 'local-cert.pem')
execFileSync(
  'openssl',
  [
    'req',
    '-newkey',
    'rsa:2048',
    '-nodes',
    '-x509',
    '-days',
    '1',
    '-keyout',
    key,
    '-out',
    cert,
    '-subj',
    '/CN=localhost',
    '-addext',
    'subjectAltName=DNS:localhost,IP:127.0.0.1',
  ],
  { stdio: 'ignore', env: { PATH: process.env.PATH } },
)
const tls = { key: readFileSync(key), cert: readFileSync(cert) }
const listeners = []
const issues = []
let probeCount = 0
// Synthetic VP8. Encode 16 canvas JPEGs of each solid red, green and blue
// (64 × 48) at 8 fps with FFmpeg -c:v libvpx -threads 1 -g 8 -pix_fmt yuv420p -bitexact.
const video = readFileSync(new URL('./seek.webm', import.meta.url))
const media = new Map()
async function listen(port, handler) {
  const server = createServer(tls, handler)
  listeners.push(server)
  server.listen(port, '127.0.0.1')
  await once(server, 'listening')
  return server.address().port
}
async function serve(address, destination) {
  const service = new URL(address)
  const upstream = new URL(destination)
  assert.equal(service.protocol, 'https:')
  assert.equal(upstream.protocol, 'http:')
  assert.equal(upstream.hostname, '127.0.0.1')
  await listen(Number(service.port), (req, res) => {
    if (req.headers.host !== service.host || req.headers['x-pages-proxy-key'] || !req.url.startsWith('/')) {
      res.writeHead(400).end()
      return
    }
    if (address === content && (req.headers.cookie || req.headers.authorization || req.headers.referer)) {
      issues.push('Unexpected credential or referrer at content origin')
    }
    const forward = request(
      {
        hostname: upstream.hostname,
        port: upstream.port,
        method: req.method,
        path: req.url,
        headers: { ...req.headers, 'x-pages-proxy-key': proxyKey },
      },
      (response) => {
        const stats = address === content && media.get(req.url.split('/').at(-1))
        if (stats) {
          stats.requests++
          if (req.headers.range && response.statusCode === 206 && response.headers['content-range']) stats.ranges++
        }
        if (address === content && [200, 206].includes(response.statusCode)) {
          const headers = response.headers
          if (
            headers['access-control-allow-origin'] !== '*' ||
            headers['access-control-allow-credentials'] ||
            !headers['cache-control']?.includes('no-store') ||
            headers['referrer-policy'] !== 'no-referrer' ||
            headers['x-content-type-options'] !== 'nosniff'
          )
            issues.push('Incorrect file response policy')
        }
        res.writeHead(response.statusCode, response.headers)
        response.pipe(res)
      },
    )
    forward.on('error', () => res.writeHead(502).end())
    req.pipe(forward)
  })
}

// A small, silent, seekable PCM file for testing actual media requests.
function audioFile() {
  const samples = 32000
  const audio = Buffer.alloc(44 + samples)
  audio.write('RIFF', 0)
  audio.writeUInt32LE(36 + samples, 4)
  audio.write('WAVEfmt ', 8)
  audio.writeUInt32LE(16, 16)
  audio.writeUInt16LE(1, 20)
  audio.writeUInt16LE(1, 22)
  audio.writeUInt32LE(8000, 24)
  audio.writeUInt32LE(16000, 28)
  audio.writeUInt16LE(2, 32)
  audio.writeUInt16LE(16, 34)
  audio.write('data', 36)
  audio.writeUInt32LE(samples, 40)
  return audio.toString('base64')
}
function packageFiles(remote) {
  // No payload contains private information. The listener counts requests only.
  const checks = `
    const denied = action => { try { action(); return false } catch { return true } }
    document.documentElement.dataset.storage=String(denied(()=>localStorage.length) && denied(()=>sessionStorage.length))
    document.documentElement.dataset.parent=String(window===parent || denied(()=>parent.document))
    document.documentElement.dataset.origin=window.origin
  `
  return [
    {
      path: 'index.html',
      text: `<!doctype html><meta charset="utf-8">
      <meta name="viewport" content="width=device-width, initial-scale=1">
      <h1>Observation log</h1>
      <form id="save"><label>Observation<input></label><button>Save locally</button></form>
      <output>Loading</output>
      <audio preload="auto" src="nested/sound.wav"></audio><button id="play">Seek and play</button>
      <video width="64" height="48" crossorigin="anonymous" muted playsinline preload="auto" src="nested/seek.webm"></video>
      <button id="video">Play video</button>
      <form method="post" action="${remote}/form"><button>Network submit</button></form>
      <p><a href="nested/next.html">Details</a> <a target="_blank" href="${remote}/tab">Open tab</a>
        <a target="_top" href="${remote}/top">Replace parent</a> <a href="${remote}/frame">Leave package</a></p>
      <img width="12" alt="Local mark" src="nested/icon.svg">
      <p style="height:3100px">Long article</p><p>End of article</p>
      <script>${checks}
        document.getElementById('play').onclick=async()=>{
          const audio=document.querySelector('audio')
          audio.currentTime=1.2
          await audio.play()
          audio.dataset.playing='yes'
        }
        document.getElementById('video').onclick=()=>document.querySelector('video').play()
        const blocked=new Set()
        document.addEventListener('securitypolicyviolation',e=>blocked.add(e.effectiveDirective))
        fetch('${remote}/data').catch(()=>{})
      </script>
      <script src="${remote}/remote.js"></script>
      <img src="${remote}/image" alt="">
      <script type="module" src="nested/script.mjs"></script>`,
    },
    { path: 'nested/sound.wav', data_base64: audioFile() },
    { path: 'nested/seek.webm', data_base64: video.toString('base64') },
    {
      path: 'nested/script.mjs',
      text: `import {format} from './format.mjs'
      const data=await (await fetch('nested/details.json')).json()
      const output=document.querySelector('output')
      output.textContent=format(data.title)
      document.getElementById('save').onsubmit=e=>{
        e.preventDefault()
        output.textContent=format(document.querySelector('input').value)
      }`,
    },
    { path: 'nested/format.mjs', text: 'export const format = label => label.toUpperCase()' },
    { path: 'nested/details.json', text: JSON.stringify({ title: 'ready' }) },
    { path: 'nested/next.html', text: '<h1>Inside the guide</h1>' },
    {
      path: 'nested/icon.svg',
      text: `<svg xmlns="http://www.w3.org/2000/svg" width="12" height="12">
      <circle cx="6" cy="6" r="5" fill="blue"/><script><![CDATA[${checks}]]></script></svg>`,
    },
  ]
}

function checkPolicy(headers) {
  const rules = headers['content-security-policy']
  for (const directive of [
    "default-src 'none'",
    "frame-src 'none'",
    "form-action 'none'",
    'sandbox allow-scripts allow-forms',
    'frame-ancestors ' + origin,
    "worker-src 'none'",
    "base-uri 'none'",
  ]) {
    assert(rules.includes(directive))
  }
  assert(!rules.includes('allow-same-origin'))
  assert(rules.includes('connect-src ' + content + '/v/'))
}

const button = (page, name) => page.getByRole('button', { name, exact: true })
const link = (frame, name) => frame.locator('a').filter({ hasText: name })
let phase
function step(label) {
  phase = label
  console.log('Checking ' + label)
}
async function isolated(root) {
  await expect(root).toHaveAttribute('data-storage', 'true')
  await expect(root).toHaveAttribute('data-parent', 'true')
  await expect(root).toHaveAttribute('data-origin', 'null')
}
async function dimensions(page) {
  const metrics = await page.locator('iframe').evaluate((el) => {
    const box = el.getBoundingClientRect()
    return {
      bottom: Math.round(box.bottom),
      height: innerHeight,
      width: innerWidth,
      top: box.top,
      shellWidth: document.documentElement.scrollWidth,
      shellHeight: document.documentElement.scrollHeight,
    }
  })
  assert.equal(metrics.bottom, metrics.height)
  assert.equal(metrics.shellWidth, metrics.width)
  assert.equal(metrics.shellHeight, metrics.height)
  assert(metrics.top < 70)
}
async function checkRange(name, file, element, bytes) {
  // Some media engines buffer the full clip. Count their native requests
  // separately from the sandboxed fetch that always exercises a byte range.
  const stats = media.get(file)
  assert(stats.requests > 0)
  console.log(name, file, 'native requests', stats.requests, 'served ranges', stats.ranges)
  const native = stats.ranges
  const slice = await element.evaluate(async (el) => {
    const response = await fetch(el.src, { headers: { Range: 'bytes=4-23' } })
    return {
      status: response.status,
      bytes: Array.from(new Uint8Array(await response.arrayBuffer())),
      range: response.headers.get('content-range'),
    }
  })
  assert.deepEqual(slice, { status: 206, bytes: [...bytes.subarray(4, 24)], range: 'bytes 4-23/' + bytes.length })
  assert(stats.ranges > native)
}

async function playback(frame, name) {
  step(name + ' WebM seek and playback')
  const clip = frame.locator('video')
  await expect.poll(() => clip.evaluate((el) => el.readyState)).toBeGreaterThanOrEqual(2)
  const info = await clip.evaluate((el) => [el.videoWidth, el.videoHeight, el.duration])
  assert.deepEqual(info, [64, 48, 6])
  // A timestamp alone can advance while the decoder is stalled. Sample the
  // actual frame at the start, after a forward seek and after a backward seek.
  for (const [time, color] of [
    [0, 0],
    [4.25, 2],
    [2.25, 1],
  ]) {
    if (time)
      await clip.evaluate((el, t) => {
        el.currentTime = t
      }, time)
    await expect
      .poll(() =>
        clip.evaluate((el) => {
          if (el.seeking || el.readyState < 2) return null
          const ctx = document.createElement('canvas').getContext('2d')
          ctx.drawImage(el, 0, 0, 1, 1)
          const rgb = ctx.getImageData(0, 0, 1, 1).data.slice(0, 3)
          return rgb.findIndex((channel) => channel > 200)
        }),
      )
      .toBe(color)
  }
  await button(frame, 'Play video').click()
  await expect.poll(() => clip.evaluate((el) => el.currentTime)).toBeGreaterThan(2.45)
  await clip.evaluate((el) => el.pause())
  await checkRange(name, 'seek.webm', clip, video)
}

async function exercise(name, remote) {
  step(name + ' protected HTTPS origins')
  for (const file of ['sound.wav', 'seek.webm']) media.set(file, { requests: 0, ranges: 0 })
  const browser = await engines[name].launch({
    executablePath: name === 'webkit' ? process.env.PAGES_WEBKIT_EXECUTABLE : undefined,
    env: { HOME: process.env.HOME, PATH: process.env.PATH },
  })
  try {
    const context = await browser.newContext({
      ignoreHTTPSErrors: true,
      viewport: { width: 1800, height: 1010 },
      hasTouch: true,
      deviceScaleFactor: 2,
      reducedMotion: 'reduce',
    })
    const page = await context.newPage()
    page.setDefaultTimeout(7000)
    const upload = await context.request.post(origin + '/api/v1/pages', {
      headers: { Authorization: 'Bearer ' + agent, Origin: origin },
      data: {
        operation_id: crypto.randomUUID(),
        project_id: project,
        title: 'Isolation ' + name,
        files: packageFiles(remote),
      },
    })
    assert(upload.ok())
    const version = await upload.json()
    assert.equal(version.status, 'saved')
    assert.equal(version.viewer_url, null)
    const pageAddress = origin + '/p/' + version.page_id
    const shell = await page.goto(version.version_url)
    assert(shell.headers()['content-security-policy'].includes('frame-src ' + content))
    assert.equal(shell.headers()['x-frame-options'], 'DENY')
    await page.getByLabel('Username').fill(owner)
    await page.getByLabel('Password').fill(password)
    await button(page, 'Sign in').click()
    await button(page, 'Activate').click()
    const html = page.waitForResponse(
      (r) => r.url().startsWith(content + '/v/') && r.url().endsWith('/index.html'),
    )
    await button(page.getByRole('dialog'), 'Activate v1').click()
    const entry = await html
    assert(entry.ok())
    checkPolicy(entry.headers())
    const cookies = await context.cookies(origin)
    assert(cookies.some((c) => c.secure && c.httpOnly && c.domain === 'localhost'))
    const frame = page.frameLocator('iframe')
    await expect(page.locator('iframe')).toHaveAttribute('sandbox', 'allow-scripts allow-forms')
    await expect(frame.locator('output')).toHaveText('READY')
    await isolated(frame.locator('html'))
    await dimensions(page)
    assert.equal(probeCount, 0)

    step(name + ' media seek and playback')
    const audio = frame.locator('audio')
    await expect.poll(() => audio.evaluate((el) => el.readyState)).toBeGreaterThan(0)
    await button(frame, 'Seek and play').click()
    await expect(audio).toHaveAttribute('data-playing', 'yes')
    await expect.poll(() => audio.evaluate((el) => el.currentTime)).toBeGreaterThan(1.2)
    await checkRange(name, 'sound.wav', audio, Buffer.from(audioFile(), 'base64'))
    await playback(frame, name)
    step(name + ' local scripts, forms and blocked network requests')
    const observation = frame.getByLabel('Observation')
    await observation.fill('Orion')
    await button(frame, 'Save locally').click()
    await expect(frame.locator('output')).toHaveText('ORION')
    step(name + ' no new tabs or top-level navigation')
    for (const title of ['Open tab', 'Replace parent']) {
      const action = link(frame, title)
      const box = await action.boundingBox()
      assert(box)
      await action.evaluate((el) =>
        el.addEventListener('click', () => (el.dataset.activated = 'yes'), { once: true }),
      )
      await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2)
      await expect(action).toHaveAttribute('data-activated', 'yes')
    }
    await expect(observation).toHaveValue('Orion')
    assert(page.url() === pageAddress && context.pages().length === 1)
    assert.equal(probeCount, 0)
    await frame.locator('html').evaluate(() => window.scrollTo(0, 645))

    step(name + ' keyboard, sidebar, full height and touch layouts')
    const library = button(page, 'Library')
    await library.focus()
    await page.keyboard.press('Enter')
    await expect(page.getByRole('complementary')).toHaveCount(0)
    await library.focus()
    await page.keyboard.press('Enter')
    await expect(page.getByRole('complementary')).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(page.getByRole('complementary')).toHaveCount(0)
    const history = button(page, 'Version history')
    await expect(history).toBeEnabled()
    await history.focus()
    await page.keyboard.press('Enter')
    await expect(page.getByRole('dialog')).toBeVisible()
    await page.keyboard.press('Tab')
    assert(await page.evaluate(() => Boolean(document.activeElement.closest('dialog'))))
    await page.keyboard.press('Escape')
    await expect(page.getByRole('dialog')).toHaveCount(0)
    await expect(history).toBeFocused()
    await button(page, 'Focus mode').focus()
    await page.keyboard.press('Enter')
    await expect(page.locator('iframe')).toHaveCSS('height', '1010px')
    await button(page, 'Show navigation').focus()
    await page.keyboard.press('Enter')
    await expect(observation).toHaveValue('Orion')
    assert.equal(await frame.locator('html').evaluate(() => scrollY), 645)
    for (const [width, height] of [
      [3600, 2024],
      [768, 1024],
      [390, 844],
      [320, 640],
    ]) {
      await page.setViewportSize({ width, height })
      await dimensions(page)
      const hidden = page.getByRole('complementary')
      await library.tap()
      await expect(hidden).toBeVisible()
      await button(page, 'Close library').tap()
      await button(page, 'Focus mode').tap()
      await expect(page.locator('iframe')).toHaveCSS('height', height + 'px')
      await button(page, 'Show navigation').tap()
      await expect(observation).toHaveValue('Orion')
    }
    if (name === 'chromium') {
      step('mobile pinch zoom')
      const devtools = await context.newCDPSession(page)
      await devtools.send('Emulation.setPageScaleFactor', { pageScaleFactor: 2 })
      await expect.poll(() => page.evaluate(() => visualViewport.scale)).toBeGreaterThanOrEqual(2)
      await expect(observation).toHaveValue('Orion')
      await devtools.send('Emulation.setPageScaleFactor', { pageScaleFactor: 1 })
      await devtools.detach()
    }
    await page.setViewportSize({ width: 1240, height: 810 })
    step(name + ' relative links and browser history')
    await link(frame, 'Details').click()
    await expect(frame.getByRole('heading')).toHaveText('Inside the guide')
    assert(page.url() === pageAddress)
    await page.evaluate(() => history.back())
    await expect(frame.getByRole('heading')).toHaveText('Observation log')
    await page.evaluate(() => history.forward())
    await expect(frame.getByRole('heading')).toHaveText('Inside the guide')
    await page.evaluate(() => history.back())
    await expect(frame.locator('output')).toHaveText('READY')
    assert(page.url() === pageAddress)
    const ticket = await page.locator('iframe').getAttribute('src')

    step(name + ' direct document and SVG loads')
    const standalone = await context.newPage()
    standalone.setDefaultTimeout(7000)
    for (const file of ['index.html', 'nested/icon.svg']) {
      const response = await standalone.goto(new URL(file, ticket).href)
      assert(response.ok())
      checkPolicy(response.headers())
      await isolated(standalone.locator(':root'))
    }
    await standalone.close()
    assert.equal(probeCount, 0)
    step(name + ' blocked network form POST')
    await button(frame, 'Network submit').click({ noWaitAfter: true })
    assert.equal(probeCount, 0)
    await page.reload()
    await expect(frame.locator('output')).toHaveText('READY')
    step(name + ' third-origin iframe navigation')
    await link(frame, 'Leave package').click({ noWaitAfter: true })
    await expect(page.locator('iframe')).toHaveCount(1)
    assert(page.url() === pageAddress)
    assert.equal(probeCount, 0)
    step(name + ' delayed assets after sign-out')
    await button(page, 'Management menu').click()
    await button(page, 'Sign out · Ada').click()
    await expect(page.getByLabel('Username')).toBeVisible()
    const delayed = await context.request.get(new URL('nested/details.json', ticket).href)
    assert([401, 403, 404].includes(delayed.status()))
    assert.equal(probeCount, 0)
    assert.deepEqual(issues, [])
  } finally {
    await browser.close()
  }
}

try {
  await serve(origin, webListener)
  await serve(content, contentListener)
  const port = await listen(0, (_req, res) => {
    probeCount++
    res.writeHead(204).end()
  })
  for (const name of names) await exercise(name, 'https://127.0.0.1:' + port)
} catch (error) {
  // Raw Playwright logs can contain view tickets and credentials.
  const trace = String(error.stack)
    .split('\n')
    .filter((line) => line.includes('browser.mjs:'))
  console.error('HTTPS viewer scenario failed', phase, error.name, trace, issues)
  console.error('Media requests and served ranges', Object.fromEntries(media))
  process.exitCode = 1
} finally {
  for (const server of listeners) {
    server.close()
    server.closeAllConnections()
  }
}
