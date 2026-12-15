// The published screenshot and help-reader gate run against the installed UI,
// the official MCP SDK and a fresh PostgreSQL library.
import { chromium } from '../../web/node_modules/playwright/index.mjs'
import { execFileSync } from 'node:child_process'
import { readFile } from 'node:fs/promises'
import { strict as assert } from 'node:assert'
import { openPagesMcp } from '../mcp_sdk.mjs'
import { tasks } from './tasks.mjs'
import { articleFigures } from './figures.mjs'
const { PAGES_GUIDE_ORIGIN: origin, PAGES_TOKEN: token, PAGES_FIXTURE_PROJECT: project_id } = process.env
assert.match(origin, /^http:\/\/localhost:\d+$/)
const { call, close } = await openPagesMcp(origin, token)
const browser = await chromium.launch()
try {
  const seed = JSON.parse(await readFile('tests/fixtures/library.json', 'utf8'))
  const folder = async (title) =>
    (await call('create_folder', { operation_id: crypto.randomUUID(), project_id, title })).id
  const field = await folder(seed.folder)
  const plan = await folder('Planning')
  await folder('Reports')
  const save = (file, title, parent) =>
    JSON.parse(
      execFileSync(
        process.env.PAGES_BINARY,
        ['create-page', file, '--json', '--name', title, '--project', project_id, '--parent', parent],
        { encoding: 'utf8', env: { ...process.env, XDG_STATE_HOME: process.env.PAGES_FIXTURE_TMP } },
      ),
    )
  const webb = save('examples/webb', 'Through Webb’s eyes', field)
  assert.equal(webb.status, 'saved')
  assert.equal(webb.active_version, null)
  const saved = [
    save('tests/fixtures/field-guide', 'Night photography', field),
    save('tests/fixtures/scroll', 'Sky journal', field),
    save('tests/fixtures/field-guide', 'Observation planner', plan),
    webb,
  ]
  const page = await browser.newPage({
    viewport: { width: 1480, height: 968 },
    deviceScaleFactor: 1,
    reducedMotion: 'reduce',
  })
  page.setDefaultTimeout(10000)
  const errors = []
  page.on('pageerror', (e) => errors.push(e.message))
  const button = (name) => page.getByRole('button', { name, exact: true })
  const activate = async (version) => {
    assert.equal(version.status, 'saved')
    await page.goto(version.version_url)
    await button('Activate').click()
    await button('Activate v' + version.version_no).click()
    await page.waitForURL(origin + '/p/' + version.page_id)
    await page.locator('iframe').waitFor()
  }
  await page.goto(origin)
  await page.getByLabel('Username').fill(process.env.PAGES_FIXTURE_LOGIN)
  await page.getByLabel('Password').fill(process.env.PAGES_FIXTURE_PASSWORD)
  await button('Sign in').click()
  await button('Management menu').waitFor()
  for (const version of saved) await activate(version)
  // Clear the last transient confirmation before capturing the reading view.
  await page.locator('.toast').waitFor({ state: 'hidden' })
  const frame = page.frameLocator('iframe')
  await frame.getByRole('heading', { name: 'Through Webb’s eyes' }).waitFor()
  await page.evaluate(() => document.fonts.ready)
  const child = page.frames()[1]
  await child.evaluate(async () => await Promise.all([...document.images].map((img) => img.decode())))
  await frame.getByRole('button', { name: 'Deep field' }).waitFor()
  if (process.env.PAGES_CAPTURE === '1') await page.screenshot({ path: 'docs/reader.png', animations: 'disabled' })
  await child.locator('[data-jump="3"]').click()
  await child.waitForFunction(() => window.scrollY > 1000)
  const { height } = await page.locator('iframe').boundingBox()
  assert(height > 900)
  const scroll = await child.evaluate(() => window.scrollY)
  const helper = await browser.newPage({ viewport: { width: 412, height: 800 } })
  await helper.goto(origin + '/help')
  await helper.locator('.guide-link').first().waitFor()
  assert.equal(await helper.locator('.guide-link').count(), Object.keys(tasks).length)
  for (const id of Object.keys(tasks)) {
    await helper.goto(origin + '/help/' + id)
    await helper.locator('.guide h1').waitFor()
    const n = await helper.locator('button.figure').count()
    assert.equal(n, articleFigures(id).size, id)
    await helper.evaluate(async () => {
      for (const image of document.images) {
        image.loading = 'eager'
        await image.decode()
      }
    })
    const zoom = helper.locator('.figure').first()
    await zoom.focus()
    await helper.keyboard.press('Enter')
    await helper.getByRole('dialog').locator('img').waitFor()
    await helper.keyboard.press('Escape')
    await helper.getByRole('dialog').waitFor({ state: 'detached' })
    assert.equal(await helper.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true, id)
  }
  // Section links must land on the intended text, including after navigating
  // from a different article in a narrow Help window.
  await helper.goto(origin + '/help/oauth')
  for (const [label, target] of [
    ['register an app', 'register-an-app'],
    ['allow API tokens', 'create-a-manual-api-token'],
  ]) {
    await helper.getByRole('link', { name: label, exact: true }).click()
    await helper.waitForFunction((id) => {
      const heading = document.getElementById(id)
      if (location.hash !== '#' + id || !heading) return false
      const { top, bottom } = heading.getBoundingClientRect()
      return top >= 0 && bottom <= innerHeight
    }, target)
  }
  await helper.close()
  assert.equal(await child.evaluate(() => window.scrollY), scroll)
  const first = await call('create_page', {
    operation_id: crypto.randomUUID(),
    project_id,
    title: seed.private,
    files: [{ path: 'index.html', text: '<main>First observation</main>' }],
  })
  const { page_id } = first
  assert(!(await call('search_pages', { q: seed.private })).items.some((i) => i.id === page_id))
  await activate(first)
  assert((await call('search_pages', { q: seed.private })).items.some((i) => i.id === page_id))
  const file = await call('read_page_files', { page_id, version_no: 1, path: 'index.html' })
  assert.match(Buffer.from(file.data_base64, 'base64').toString(), /First observation/)
  const operation_id = crypto.randomUUID()
  const receipt = await call('create_version', {
    operation_id,
    page_id,
    expected_active_version: 1,
    message: 'Verified in the field',
    files: [{ path: 'index.html', text: '<main>Observation complete</main>' }],
  })
  assert.equal(receipt.status, 'saved')
  await button('Management menu').click()
  await page.getByRole('dialog').getByRole('button', { name: 'Drafts' }).click()
  await page.locator('.draft-row').filter({ hasText: 'Verified in the field' }).click()
  await button('Preview').click()
  await page.getByRole('dialog').frameLocator('iframe').getByText('Observation complete').waitFor()
  await button('Close dialog').click()
  await button('Activate').click()
  await button('Activate v2').click()
  await page.frameLocator('iframe').getByText('Observation complete').waitFor()
  assert.equal((await call('get_submission', { submission_id: receipt.submission_id })).status, 'active')
  assert.equal((await call('get_operation', { operation_id })).status, 'saved')
  assert.deepEqual(errors, [])
  console.log(
    'CLI photo essay, complete mobile help reader, SDK versions, explicit activation and receipt passed.',
  )
} finally {
  await browser.close()
  await close()
}
