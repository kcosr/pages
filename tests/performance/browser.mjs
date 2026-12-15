// Runs only inside tests/performance.rs. The synthetic cookie never appears
// in a URL, a process argument or the timing output.
import { strict as assert } from 'node:assert'
import { createRequire } from 'node:module'

const { chromium } = createRequire(new URL('../../web/package.json', import.meta.url))('playwright')
const origin = process.env.PAGES_PERF_ORIGIN
assert(/^http:\/\/localhost:\d+$/.test(origin), 'Private fixture required')
const [name, value] = process.env.PAGES_PERF_COOKIE.split('=')
assert(name === '__Host-pages' && value)
const browser = await chromium.launch({ args: ['--no-sandbox'] })
try {
  const page = await browser.newPage({
    baseURL: origin,
    viewport: { width: 1280, height: 840 },
    reducedMotion: 'reduce',
  })
  page.setDefaultTimeout(10000)
  const failures = []
  page.on('response', (response) => {
    if (response.status() >= 400) failures.push(response.status())
  })
  page.on('pageerror', () => failures.push('client error'))
  await page
    .context()
    .addCookies([
      { name, value, domain: 'localhost', path: '/', httpOnly: true, secure: true, sameSite: 'Lax' },
    ])
  await page.goto('/folders/00000000-0000-0000-0000-000000000008')
  await page.getByRole('button', { name: 'Unpin sidebar' }).click()
  const main = page.getByRole('main')
  const button = (name) => main.getByRole('button', { name, exact: true })
  const timings = {
    folder: [],
    folderDispatch: [],
    folderRequest: [],
    folderHandler: [],
    folderTransport: [],
    folderPaint: [],
  }
  for (const label of ['selective', 'broad'])
    for (const part of ['', 'Handler', 'Queue', 'Wire', 'Download', 'Paint']) timings[label + part] = []
  const requestsByKind = new Map()
  const report = (label, times) => {
    times.sort((a, b) => a - b)
    const percentile = (p) => times[Math.ceil(p * times.length) - 1].toFixed(2)
    console.log(
      'BROWSER ' +
        label +
        ' n=' +
        times.length +
        ' p50=' +
        percentile(0.5) +
        ' p95=' +
        percentile(0.95) +
        ' max=' +
        percentile(1) +
        ' ms',
    )
  }
  // Count until the first complete frame after the target rows appear.
  const watch = (expected) =>
    page.evaluate((expected) => {
      window.painted = new Promise((resolve, reject) => {
        const timer = setTimeout(() => reject(new Error('Results missing')), 10000)
        const observer = new MutationObserver(() => {
          const first = document.querySelector('main .entry-title')
          if (first?.textContent !== expected || !first.getClientRects().length) return
          observer.disconnect()
          clearTimeout(timer)
          requestAnimationFrame(() => requestAnimationFrame(() => resolve(performance.now())))
        })
        observer.observe(document.body, { childList: true, subtree: true, characterData: true })
      })
    }, expected)
  const painted = () => page.evaluate(() => window.painted)
  console.log('BROWSER Chromium ' + browser.version())
  const branch = await button('Branch 0').getAttribute('data-selected')
  assert(branch)
  for (let index = 0; index < 20; index++) {
    await button('Branch 0').waitFor()
    await page.evaluate(() => performance.clearResourceTimings())
    await watch('Report 0')
    const start = await button('Branch 0').evaluate((el) => {
      const now = performance.now()
      el.click()
      return now
    })
    const end = await painted()
    assert.equal(await main.locator('.item-link').count(), 50)
    timings.folder.push(end - start)
    const requests = await page.evaluate(
      ([start, branch]) =>
        performance
          .getEntriesByType('resource')
          .filter((r) => r.startTime >= start && new URL(r.name).pathname === '/api/v1/items')
          .map((r) => {
            const query = new URL(r.name).searchParams
            return {
              from: r.startTime,
              until: r.responseEnd,
              handler: r.serverTiming.find((e) => e.name === 'handler')?.duration,
              kind:
                query.get('parent_id') === branch
                  ? 'selected'
                  : query.has('parent_id')
                    ? 'ancestor'
                    : query.has('shared')
                      ? 'shares'
                      : 'project',
            }
          }),
      [start, branch],
    )
    for (const { kind } of requests) requestsByKind.set(kind, (requestsByKind.get(kind) || 0) + 1)
    const selected = requests.filter((r) => r.kind === 'selected').sort((a, b) => a.until - b.until)
    assert(selected.length)
    const { from: sent, until: received, handler } = selected[0]
    assert(handler > 0)
    timings.folderDispatch.push(sent - start)
    timings.folderRequest.push(received - sent)
    timings.folderHandler.push(handler)
    timings.folderTransport.push(received - sent - handler)
    timings.folderPaint.push(end - received)
    await button('Up one folder').evaluate((el) => el.click())
  }
  console.log('BROWSER completed /items requests through folder paint', Object.fromEntries(requestsByKind))
  await button('Branch 0').waitFor()
  await page.getByRole('button', { name: 'Search', exact: true }).click()
  const field = main.getByRole('searchbox', { name: 'Search the library' })
  for (let index = 0; index < 20; index++) {
    for (const [term, expected, label] of [
      ['qu', 'Quasar XYZ', 'selective'],
      ['re', 'Report 0', 'broad'],
    ]) {
      await page.evaluate(() => performance.clearResourceTimings())
      await watch(expected)
      await field.fill(term)
      const end = await painted()
      const { started, sent, first, received, handler } = await page.evaluate((term) => {
        const r = performance.getEntriesByType('resource').find((resource) => {
          const url = new URL(resource.name)
          return url.pathname === '/api/v1/search' && url.searchParams.get('q') === term
        })
        return {
          started: r.startTime,
          sent: r.requestStart,
          first: r.responseStart,
          received: r.responseEnd,
          handler: r.serverTiming.find((e) => e.name === 'handler')?.duration,
        }
      }, term)
      assert(started > 0 && end > started && handler > 0)
      const matches = await main.locator('.item-link').count()
      assert(matches === (label === 'selective' ? 1 : 50))
      timings[label].push(end - started)
      timings[label + 'Handler'].push(handler)
      timings[label + 'Queue'].push(sent - started)
      timings[label + 'Wire'].push(first - sent - handler)
      timings[label + 'Download'].push(received - first)
      timings[label + 'Paint'].push(end - received)
    }
  }
  for (const [label, times] of Object.entries(timings)) report(label, times)
  assert.deepEqual(failures, [])
} finally {
  await browser.close()
}
