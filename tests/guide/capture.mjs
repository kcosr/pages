import { tasks, team } from './tasks.mjs'
import { articleFigures, calloutCount, inspectPng, requireWeb, root } from './figures.mjs'
import { mkdir, readFile, readdir, writeFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { strict as assert } from 'node:assert'

const { chromium, expect } = requireWeb('@playwright/test')
const filter = process.env.PAGES_GUIDE_FILTER || process.argv[2]
const origin = process.env.PAGES_GUIDE_ORIGIN

// Reject unmasked fixture credentials, one-time tokens or usable sharing links
// before taking a screenshot. Never include the detected value in an error.
async function checkRedactions(page, name, sensitive) {
  for (const frame of page.frames()) {
    const text = await frame.evaluate(() =>
      [
        document.body?.innerText,
        ...[...document.querySelectorAll('input:not([type=hidden],[type=password]),textarea')]
          .filter((el) => el.checkVisibility({ visibilityProperty: true }))
          .map((el) => el.value),
      ].join('\n'),
    )
    assert(
      !sensitive.some((value) => value && text.includes(value)) &&
        !/(?:^|[^\w-])[\w-]{43}(?![\w-])|\/s#[\w-]{8,}/.test(text),
      'Mask credentials before capturing ' + name,
    )
  }
}

export function figureSession(chapter, { sensitive = [], write = false } = {}) {
  const pending = articleFigures(chapter)
  assert(!write || process.env.PAGES_CAPTURE === '1', 'Capture requires an explicit write request')
  return {
    figure: (...args) => captureFigure({ pending, write, sensitive }, ...args),
    finish: () =>
      assert.deepEqual([...pending.keys()], [], 'Referenced figures missing from ' + chapter + ' capture'),
  }
}

async function captureFigure({ pending, write, sensitive }, page, name, targets, positions = []) {
  const expected = pending.get(name)
  assert(expected, 'Unreferenced or duplicate capture ' + name)
  assert(targets.length > 0, 'No callout targets for ' + name)
  if (expected.count) assert.equal(targets.length, expected.count, 'Caption and target count differ in ' + name)
  await page.evaluate(async () => {
    await document.fonts.ready
    await Promise.all([...document.images].map((im) => im.decode()))
  })
  await checkRedactions(page, name, sensitive)
  const overlay = []
  for (const target of targets) {
    await target.waitFor({ state: 'visible' })
    assert.equal(await target.count(), 1)
    await expect(target).toBeInViewport({ ratio: 0.99 })
    const rect = await target.boundingBox()
    const size = page.viewportSize()
    assert(
      rect &&
        rect.x >= 0 &&
        rect.y >= 0 &&
        rect.x + rect.width <= size.width &&
        rect.y + rect.height <= size.height,
      'Clipped callout ' + target,
    )
    const position =
      positions[overlay.length] ??
      (await target.evaluate((el) =>
        el.closest('.actions') && el.classList.contains('primary') ? 'right' : null,
      ))
    overlay.push({ ...rect, position })
  }
  await page.evaluate((rects) => {
    const layer = document.createElement('div')
    layer.id = 'capture-calls'
    Object.assign(layer.style, { position: 'fixed', inset: '0', pointerEvents: 'none', zIndex: 2147483647 })
    ;(document.querySelector('dialog[open]:last-of-type') ?? document.body).append(layer)
    rects.forEach(({ x, y, width, height, position }, idx) => {
      const box = document.createElement('div')
      Object.assign(box.style, {
        position: 'absolute',
        top: y - 4 + 'px',
        left: x - 4 + 'px',
        width: width + 8 + 'px',
        height: height + 8 + 'px',
        border: '3px solid #bd3d17',
        borderRadius: '9px',
        boxShadow: '0 0 0 2px white',
        boxSizing: 'border-box',
      })
      const badge = document.createElement('div')
      badge.innerText = String(idx + 1)
      const pos = position ?? (y < 43 && height < 44 ? 'bottom' : x >= 42 ? 'left' : 'right')
      const at = pos === 'left' ? x - 36 : pos === 'right' ? x + width + 9 : x + width / 2 - 13
      const top = pos === 'top' ? y - 36 : pos === 'bottom' ? y + height + 9 : y + height / 2 - 13
      Object.assign(badge.style, {
        position: 'absolute',
        left: Math.max(3, Math.min(innerWidth - 30, at)) + 'px',
        top: Math.max(3, Math.min(innerHeight - 30, top)) + 'px',
        height: '26px',
        width: '26px',
        color: 'white',
        borderRadius: '100%',
        background: '#a12b0a',
        font: 'bold 16px/26px sans-serif',
        textAlign: 'center',
        boxShadow: '0 0 0 2px white',
      })
      layer.append(box, badge)
    })
  }, overlay)
  try {
    const data = await page.screenshot({ animations: 'disabled', caret: 'hide' })
    const image = inspectPng(data, name)
    assert.equal(calloutCount(image, name), targets.length, 'Missing markers in ' + name)
    if (write) {
      await mkdir(dirname(expected.path), { recursive: true })
      await writeFile(expected.path, data)
    } else {
      const saved = inspectPng(await readFile(expected.path), name)
      assert.equal(calloutCount(saved, name), targets.length, 'Saved callout count differs in ' + name)
      if (image.width !== saved.width || image.height !== saved.height) {
        console.warn('Review size change in ' + name)
      } else if (!image.data.equals(saved.data)) {
        const current = new Uint32Array(image.data.buffer, image.data.byteOffset, image.data.length / 4)
        const previous = new Uint32Array(saved.data.buffer, saved.data.byteOffset, saved.data.length / 4)
        let changed = 0
        for (let i = 0; i < current.length; i++) if (current[i] !== previous[i]) changed++
        console.warn('Review visual change in ' + name + ' (' + changed + ' pixels)')
      }
    }
    pending.delete(name)
    console.log(name, overlay.length, 'annotations')
  } finally {
    await page.locator('#capture-calls').evaluate((el) => el.remove())
  }
}
const project = process.env.PAGES_FIXTURE_PROJECT
async function scenario(browser, chapter, figure, sensitive) {
  assert(Object.hasOwn(tasks, chapter), 'Unknown article')
  const page = await browser.newPage({
    baseURL: origin,
    viewport: chapter === 'start' ? { width: 960, height: 640 } : { width: 1280, height: 840 },
    locale: 'en-US',
    timezoneId: 'UTC',
    reducedMotion: 'reduce',
  })
  page.setDefaultTimeout(8000)
  await page.goto('/')
  const login = page.getByLabel('Username')
  await login.fill(process.env.PAGES_FIXTURE_LOGIN)
  if (chapter === 'start') {
    await figure(page, 'start/sign-in', [
      login,
      page.getByLabel('Password'),
      page.getByRole('button', { name: 'Sign in', exact: true }),
    ])
    return page.close()
  }
  await page.getByLabel('Password').fill(process.env.PAGES_FIXTURE_PASSWORD)
  const signed = page.waitForResponse(
    (r) => r.url().endsWith('/api/v1/session') && r.request().method() === 'POST',
  )
  await page.getByRole('button', { name: 'Sign in', exact: true }).click()
  const session = await (await signed).json()
  assert(session.csrf_token, 'No session')
  sensitive.push(session.csrf_token)
  function request(machine) {
    return async (path, data, method = data === undefined ? 'GET' : 'POST') => {
      const headers = { 'Content-Type': 'application/json', Origin: origin }
      if (machine) headers.Authorization = 'Bearer ' + process.env.PAGES_TOKEN
      else headers['X-CSRF-Token'] = session.csrf_token
      if (data !== undefined && !/preview$|^\/(session|views|links\/redeem|admin\/directory)/.test(path))
        data = { operation_id: crypto.randomUUID(), ...data }
      const url = origin + '/api/v1' + path
      const r = machine
        ? await fetch(url, { headers, method, body: JSON.stringify(data) })
        : await page.request.fetch(url, { method, headers, data })
      const value = await r.json()
      if (value.error) throw Error(method + ' ' + path + ' failed ' + value.error.code + ' ' + value.error.message)
      return value
    }
  }
  const api = request(false),
    agent = request(true)
  // A credential can save a version. Use the signed-in editor to activate
  // fixtures, just as in the human-only default workflow.
  const activate = async (version) => {
    assert.equal(version.status, 'saved')
    const active = await api('/pages/' + version.page_id + '/activations', {
      version_no: version.version_no,
      expected_activation: version.activation_no,
    })
    assert.equal(active.status, 'active')
    assert.equal(active.active_version, version.version_no)
    return active
  }
  const createActive = async (input) => activate(await agent('/pages', input))
  const seed = JSON.parse(await readFile(resolve(root, 'tests/fixtures/library.json'), 'utf8'))
  const existing = (await agent('/items?project_id=' + project)).items.find((i) => i.title === seed.folder)
  const folder = existing?.id ?? (await agent('/folders', { project_id: project, title: seed.folder })).id
  const files = []
  const fixture = resolve(root, 'tests/fixtures/field-guide')
  for (const path of await readdir(fixture))
    files.push({ path, text: await readFile(resolve(fixture, path), 'utf8') })
  const existingPage = (await agent('/items?parent_id=' + folder)).items.find(
    (i) => i.title === 'Through Webb’s eyes',
  )
  const guide = existingPage
    ? await api('/pages/' + existingPage.id).then(({ active_version }) => ({
        page_id: existingPage.id,
        active_version: active_version,
      }))
    : await createActive({ title: 'Through Webb’s eyes', project_id: project, parent_id: folder, files })
  await page.goto('/')
  await page.getByRole('button', { name: 'Management menu' }).waitFor()
  const { capture } = await import('./' + chapter + '.mjs')
  await capture({ page, figure, api, agent, activate, createActive, project, folder, guide, origin, sensitive })
  await page.close()
}
if (import.meta.main) {
  assert(origin && /^http:\/\/localhost:\d+$/.test(origin), 'Use the isolated local fixture server')
  const chapters = filter
    ? [filter]
    : Object.keys(tasks).filter(
        (k) => k !== 'microsoft' && team.has(k) === (process.env.PAGES_UI_SCENARIO === 'guide-team'),
      )
  const browser = await chromium.launch({ args: ['--no-sandbox'] })
  try {
    for (const chapter of chapters) {
      const sensitive = [process.env.PAGES_FIXTURE_PASSWORD, process.env.PAGES_TOKEN]
      const { figure, finish } = figureSession(chapter, { sensitive, write: process.env.PAGES_CAPTURE === '1' })
      await scenario(browser, chapter, figure, sensitive)
      finish()
    }
  } finally {
    await browser.close()
  }
}
