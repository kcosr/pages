// Driven exclusively by the disposable service in tests/live.rs.
import { chromium, expect } from '@playwright/test'
import { randomUUID } from 'node:crypto'
import assert from 'node:assert/strict'

const {
  PAGES_GUIDE_ORIGIN: origin,
  PAGES_FIXTURE_CONTENT: contentOrigin,
  PAGES_FIXTURE_LOGIN: owner,
  PAGES_FIXTURE_PASSWORD: password,
  PAGES_UI_SCENARIO: scenario,
} = process.env
assert(['web', 'team'].includes(scenario) && owner && password)
assert.equal(new URL(origin).hostname, 'localhost')
assert.equal(new URL(contentOrigin).hostname, '127.0.0.1')

const browser = await chromium.launch()
const team = scenario === 'team'
const button = (page, name) => page.getByRole('button', { name, exact: typeof name === 'string' })
let last = ''
const click = (page, name) => {
  last = String(name)
  return button(page, name).click()
}
const main = (page) => page.getByRole('main')
const pageErrors = []
const failures = []
function step(action) {
  console.log('Checking ' + action)
}

const viewport = { width: 1420, height: 1040 }
async function tab(context) {
  const page = context ? await context.newPage() : await browser.newPage({ viewport })
  page.setDefaultTimeout(6500)
  page.on('pageerror', (e) => pageErrors.push(e.name))
  page.on('dialog', (d) => d.accept())
  page.on('response', async (r) => {
    if (r.status() < 400 || !r.url().startsWith(origin + '/api/v1/')) return
    const path = new URL(r.url()).pathname
    if (r.status() === 401 && ['/api/v1/session', '/api/v1/links/redeem'].includes(path)) return
    const code = (await r.json().catch(() => ({}))).error?.code
    failures.push([path, r.status(), code])
  })
  return page
}
async function login(page, username, pass) {
  await page.getByLabel('Username').fill(username)
  await page.getByLabel('Password').fill(pass)
  await click(page, 'Sign in')
}
async function createFolder(page, title) {
  await click(main(page), 'New folder')
  await page.getByLabel('Name', { exact: true }).fill(title)
  await click(page, 'Create folder')
  await expect(button(main(page), title)).toBeVisible()
}
const html = `<!doctype html><meta charset="UTF-8">
<h1>Field notes</h1><img src="mark.svg" alt="Mark">
<form id="local"><input aria-label="Note"><button>Remember</button></form>
<output>Waiting</output>
<form action="submit" method="post"><button>Send</button></form>
<a href="next.html">Read on</a>
<script type="module" src="app.js"></script>
<div style="height:2700px"></div>`
const assets = [
  [
    'app.js',
    `import {label} from './lib.mjs'
  const data = await (await fetch('./guide.json')).json()
  const output = document.querySelector('output')
  const message = label(data.title)
  output.textContent = message
  document.querySelector('form').addEventListener('submit',event=>{
    event.preventDefault()
    output.textContent=message+' '+document.querySelector('input').value
  })`,
  ],
  ['lib.mjs', 'export const label = title => title.toUpperCase()'],
  ['guide.json', JSON.stringify({ title: 'Welcome', detail: 'A'.repeat(66000) })],
  [
    'mark.svg',
    '<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24"><circle cx="12" cy="12" r="10"/></svg>',
  ],
  ['next.html', '<h1>Further reading</h1>'],
].map(([name, text]) => ({ name, mimeType: 'text/plain', buffer: Buffer.from(text) }))
async function testFrame(page) {
  const frame = page.frameLocator('iframe')
  await expect(frame.getByRole('status')).toHaveText('WELCOME')
  await expect.poll(() => frame.getByAltText('Mark').evaluate((e) => e.naturalWidth)).toEqual(24)
  const sandbox = await frame.getByRole('status').evaluate(() => {
    let access = false
    try {
      access = Boolean(parent.document)
    } catch {}
    return { access, origin: window.origin, referrer: document.referrer }
  })
  assert.deepEqual(sandbox, { access: false, origin: 'null', referrer: '' })
  assert.equal(new URL(await page.locator('iframe').getAttribute('src')).origin, contentOrigin)
  return frame
}
async function saveVersion(page) {
  await click(page, 'Save version')
  await expect(page).toHaveURL(/\/versions\/[^/]+$/)
  await expect(main(page).getByRole('heading', { name: 'Source files' })).toBeVisible()
}
async function activate(page, version) {
  await click(page, 'Activate')
  await click(page.getByRole('dialog'), 'Activate v' + version)
  await expect(page.locator('iframe')).toBeVisible()
}

function checkAddress(address, secret) {
  const url = new URL(address)
  assert(!url.href.includes(secret))
  for (const [key, value] of url.searchParams) assert(!key.includes(secret) && !value.includes(secret))
}

async function useAndRevokeLink(page, memberPassword) {
  const url = await page.getByLabel('Sharing link').inputValue()
  const secret = new URL(url).hash.slice(1)
  assert(secret && url === origin + '/s#' + secret)
  const context = await browser.newContext({ viewport })
  const guest = await tab(context)
  const requests = []
  context.on('request', (request) => requests.push(request))
  await guest.goto(url)
  if (memberPassword) await login(guest, 'sam', memberPassword)
  await testFrame(guest)
  assert(guest.url() === origin + '/s')
  const src = await guest.locator('iframe').getAttribute('src')
  assert(src.startsWith(contentOrigin + '/v/'))
  if (memberPassword) {
    // Check discoverability while the link is still active and the shared
    // page remains open in the original tab.
    const library = await tab(context)
    await library.goto(origin + '/shared')
    await expect(main(library).getByText('No shared folders or pages')).toBeVisible()
    await library.getByLabel('Select project').selectOption({ label: 'Fieldwork' })
    await expect(button(main(library), 'New page')).toBeVisible()
  }
  const files = [src, new URL('guide.json', src).href]
  async function status(file) {
    // Bypass the browser cache and send the exact captured ticket to the
    // running content listener. Never follow a redirect to a sign-in page.
    const response = await guest.request.get(file, { maxRedirects: 0 })
    const code = response.status()
    await response.dispose()
    return code
  }
  for (const file of files) assert.equal(await status(file), 200)
  await click(page, 'Done')
  await click(page, 'Revoke')
  await expect(page.getByText('Link revoked')).toBeVisible()
  for (const file of files) assert([401, 403, 404].includes(await status(file)))
  await click(page, 'Close dialog')
  // Include the first navigation, the restricted sign-in round trip and
  // iframe subresources. The redemption body is the sole secret transport.
  assert(requests.some((request) => request.url() === origin + '/s'))
  for (const file of files) assert(requests.some((request) => request.url() === file))
  let redemptions = 0
  for (const request of requests) {
    checkAddress(request.url(), secret)
    const referrer = await request.headerValue('referer')
    if (referrer) checkAddress(referrer, secret)
    if (request.url().startsWith(contentOrigin + '/')) assert(!referrer)
    if (request.url() === origin + '/api/v1/links/redeem') {
      assert(request.method() === 'POST' && request.postDataJSON()?.secret === secret)
      redemptions++
    } else assert(!request.postData()?.includes(secret))
  }
  assert(redemptions >= (memberPassword ? 2 : 1))
  await context.close()
}

async function prepareCompetingDraft(pageUrl) {
  const second = await tab()
  await second.goto(origin)
  await login(second, owner, password)
  await expect(main(second).getByRole('heading', { name: 'My pages' })).toBeVisible()
  await second.goto(pageUrl + '/edit')
  const contents = second.getByLabel('File contents')
  await expect(contents).toHaveValue(html)
  await contents.fill(html.replace('Field notes', 'Private notes'))
  await second
    .locator('input[type=file][aria-label="Add files"]')
    .setInputFiles({ name: 'mine.txt', mimeType: 'text/plain', buffer: Buffer.from('From my draft') })
  await expect(contents).toHaveValue('From my draft')
  await click(second, 'Save draft')
  await expect(second).toHaveURL(/\/edit\?draft=/)
  await second.reload()
  await expect(contents).toHaveValue(/Private notes/)
  return second
}

async function resolveCompetingDraft(second) {
  const draft = new URL(second.url()).searchParams.get('draft')
  await click(second, 'Save version')
  const dialog = second.getByRole('dialog', { name: 'The active version changed' })
  const choose = (path, label) =>
    dialog.getByRole('group', { name: path }).getByRole('radio', { name: label }).check()
  await expect(dialog.getByText(/0 of 3 differences resolved/)).toBeVisible()
  assert.deepEqual(failures, [['/api/v1/editor/drafts/' + draft + '/version', 409, 'active_version_conflict']])
  failures.shift()
  await choose('index.html', 'Keep mine')
  await choose('mine.txt', 'Keep mine')
  await expect(button(dialog, 'Save fresh draft')).toBeDisabled()
  await choose('live.txt', 'Keep active')
  await click(dialog, 'Save fresh draft')
  await expect(second.locator('small').filter({ hasText: /Private draft saved · Based on v2/ })).toBeVisible()
  assert.notEqual(new URL(second.url()).searchParams.get('draft'), draft)
  await second.reload()
  const contents = second.getByLabel('File contents')
  await expect(contents).toHaveValue(/Private notes/)
  await click(second, /mine\.txt/)
  await expect(contents).toHaveValue('From my draft')
  await click(second, /live\.txt/)
  await expect(contents).toHaveValue('From active version')
  await click(second, 'Preview')
  const preview = await testFrame(second)
  await expect(preview.getByRole('heading')).toHaveText('Private notes')
  await click(second, 'Close dialog')
  await click(second, 'Drafts')
  await click(second, 'My drafts')
  await expect(button(second, /Continue draft/)).toHaveCount(1)
  await second.close()
}

const title = 'Sky atlas',
  folder = 'Field guides'
try {
  const page = await tab()
  step('browser login and folder creation')
  await page.goto(origin)
  await login(page, owner, password)
  await expect(main(page).getByRole('heading', { name: 'My pages' })).toBeVisible()
  await expect(page.getByLabel('Select project')).toHaveCount(team ? 1 : 0)
  await createFolder(page, folder)
  await click(main(page), folder)
  await click(main(page), 'New page')
  step('editor package upload and private preview')
  await page.getByLabel('Page title').fill(title)
  await page.getByLabel('File contents').fill(html)
  await page.locator('input[type=file][aria-label="Add files"]').setInputFiles(assets)
  await expect(button(page, /guide\.json/)).toBeVisible()
  await click(page, 'Save draft')
  await expect(page).toHaveURL(/\/p\/[^/]+\/edit\?draft=/)
  await page.reload()
  await expect(page.getByLabel('File contents')).toHaveValue(html)
  await page.getByLabel('Change summary').fill('First edition')
  await click(page, 'Save draft')
  await expect(page.getByRole('status').filter({ hasText: 'Private draft saved' })).toBeVisible()
  await click(page, 'Preview')
  await testFrame(page)
  await click(page, 'Close dialog')
  step('save an inactive version, preview, then activate')
  await saveVersion(page)
  await click(page, 'Preview')
  await testFrame(page)
  await click(page, 'Close dialog')
  await activate(page, 1)
  const pageUrl = page.url()
  const frame = await testFrame(page)
  step('form isolation, local JS, full height, sidebar and relative navigation')
  const submitted = []
  page.on('request', (r) => {
    if (r.method() === 'POST' && r.url().startsWith(contentOrigin)) submitted.push(r.method())
  })
  await click(frame, 'Send')
  await frame.getByLabel('Note').fill('Ada')
  await click(frame, 'Remember')
  await expect(frame.getByRole('status')).toHaveText('WELCOME Ada')
  assert.deepEqual(submitted, [])
  await click(page, 'Unpin sidebar')
  await page.mouse.move(1, 240)
  await click(page, 'Pin sidebar')
  await click(page, 'Focus mode')
  await expect(page.locator('iframe')).toHaveCSS('height', '1040px')
  await click(page, 'Show navigation')
  await expect(frame.getByLabel('Note')).toHaveValue('Ada')
  await frame.getByRole('link', { name: 'Read on' }).click()
  await expect(frame.getByRole('heading')).toHaveText('Further reading')
  await click(page.getByRole('navigation', { name: 'Breadcrumb' }), folder)
  await click(main(page), title)
  step('edit existing source in two sessions')
  const competing = await prepareCompetingDraft(pageUrl)
  await click(page, 'Page actions')
  await click(page, 'Edit source')
  await expect(page.getByLabel('File contents')).toHaveValue(html)
  await page.getByLabel('File contents').fill(html.replace('Field notes', 'Field notes II'))
  await page
    .locator('input[type=file][aria-label="Add files"]')
    .setInputFiles({ name: 'live.txt', mimeType: 'text/plain', buffer: Buffer.from('From active version') })
  await expect(page.getByLabel('File contents')).toHaveValue('From active version')
  await click(page, 'Save and activate')
  await click(page.getByRole('dialog'), 'Save and activate')
  await expect(frame.getByRole('heading')).toHaveText('Field notes II')
  step('replace a stale private draft and keep another version’s added file')
  await resolveCompetingDraft(competing)
  await expect(frame.getByRole('heading')).toHaveText('Field notes II')
  step('roll back by activating v1 and confirm three activations with just two versions')
  await click(page, 'Version history')
  const history = page.getByRole('dialog')
  await click(history, 'Activate')
  await click(history, 'Activate v1')
  await expect(frame.getByRole('heading')).toHaveText('Field notes')
  assert.equal(page.url(), pageUrl)
  await click(page, 'Version history')
  await expect(history.getByText('v1', { exact: true })).toBeVisible()
  await expect(history.getByText('v2', { exact: true })).toBeVisible()
  await expect(history.getByText('v3', { exact: true })).toHaveCount(0)
  await click(history, 'Activation timeline')
  await expect(history.getByText(/\bv1\b/)).toHaveCount(2)
  await expect(history.getByText(/\bv2\b/)).toHaveCount(1)
  await page.keyboard.press('Escape')
  step('settings and public snapshot')
  await page.goto(origin + '/admin')
  await page.getByLabel('Allow anyone with the link').check()
  await page.getByLabel('Enable Empty Trash').check()
  await click(page, 'Save site settings')
  await expect(page.getByText('Site settings saved')).toBeVisible()
  await page.goto(pageUrl)
  await click(page, 'Share')
  if (team) await click(page, 'Links')
  await page.getByLabel('Who can use the link').selectOption('public')
  await click(page, 'Review link')
  await click(page, 'Create link')
  await useAndRevokeLink(page)
  step('trash and restore')
  await click(page, 'Page actions')
  await click(page, 'Move to Trash')
  await click(page, 'Review changes')
  await click(page, 'Move to Trash')
  await expect(page).toHaveURL(origin + '/')
  await click(page, 'Trash')
  await click(page, 'Restore')
  await click(page, 'Review changes')
  await click(page.getByRole('dialog'), 'Restore')
  await expect(page.getByText('Restored', { exact: true })).toBeVisible()
  step('discard an unnumbered page and reclaim its storage')
  await page.goto(origin)
  await click(main(page), 'New page')
  const privateTitle = 'Unnumbered notes'
  await page.getByLabel('Page title').fill(privateTitle)
  await click(page, 'Save draft')
  await click(page, 'Discard draft')
  await click(page.getByRole('dialog'), 'Discard draft')
  await expect(page).toHaveURL(origin + '/drafts')
  await page.goto(origin + '/trash')
  if (team) await page.getByLabel('Trash in').selectOption({ label: 'My pages' })
  await expect(main(page)).toContainText('1 page with only discarded private drafts')
  await expect(main(page)).not.toContainText(privateTitle)
  await expect(button(page, 'Restore')).toHaveCount(0)
  await click(page, 'Empty Trash')
  const purge = page.getByRole('dialog')
  await click(purge, 'Review changes')
  await expect(purge).toContainText('1 page with only discarded private drafts')
  await expect(purge).not.toContainText(privateTitle)
  await expect(button(purge, 'Empty Trash')).toBeDisabled()
  await purge.getByLabel('Type My pages to confirm').fill('My pages')
  await click(purge, 'Empty Trash')
  await expect(main(page)).toContainText('Trash is empty')
  if (team) await teamScenario(page, pageUrl)
  assert.deepEqual(pageErrors, [])
  assert.deepEqual(failures, [])
} catch (e) {
  // The Playwright call log may include ticket URLs and passwords. Never emit it.
  const lines = String(e.stack).match(/service\.mjs:\d+:\d+/g)
  console.error(
    'Browser scenario failed',
    e.name,
    lines,
    last,
    failures.map(([, status, code]) => [status, code]),
    pageErrors,
  )
  process.exitCode = 1
} finally {
  await browser.close()
}

async function confirmOwners(page, before, after, folders, competingEditor) {
  const project = await page.getByLabel('Select project').inputValue()
  const path = '/api/v1/projects/' + project + '/members'
  const preview = page.waitForResponse(
    (r) => r.url() === origin + path + '-preview' && r.request().method() === 'POST',
  )
  await click(page, 'Save access')
  const response = await preview
  assert.equal(response.status(), 200)
  const change = response.request().postDataJSON()
  assert.deepEqual(Object.keys(change).sort(), ['access_version', 'grants'])
  const impact = await response.json()
  assert(impact.confirmation)
  assert.equal(impact.project_id, project)
  assert.equal(impact.access_version, change.access_version)
  assert.equal(impact.folders, folders)
  assert.equal(impact.remaining_role, 'owner')
  const dialog = page.getByRole('dialog')
  for (const [when, names] of [
    ['before', before],
    ['after', after],
  ]) {
    const owners = impact['owners_' + when]
    assert.deepEqual(owners.map((o) => o.display_name).sort(), names)
    const list = dialog.locator('.owners-' + when)
    await expect(list.locator('.owner-identifier')).toHaveText(owners.map((o) => o.id))
    for (const name of names) await expect(list).toContainText(name)
  }
  await expect(dialog.locator('.owner-impact')).toContainText('Folders · ' + folders)
  await expect(dialog.locator('.owner-role')).toContainText('after saving · Owner')
  if (competingEditor) await createFolder(competingEditor, 'Observing sites')
  const update = page.waitForResponse((r) => r.url() === origin + path && r.request().method() === 'PUT')
  await click(dialog, 'Save owner changes')
  const result = await update
  const sent = result.request().postDataJSON()
  assert(sent.operation_id && sent.confirmation === impact.confirmation, 'Expected signed owner change')
  assert.equal(sent.access_version, change.access_version)
  assert.deepEqual(sent.grants, change.grants)
  if (competingEditor) {
    assert.equal(result.status(), 409)
    await expect.poll(() => failures).toEqual([[path, 409, 'preview_stale']])
    failures.shift()
    await expect(button(dialog, 'Save owner changes')).toBeDisabled()
    await click(dialog, 'Reload members')
    await expect(dialog.getByLabel('Role for Ada')).toHaveValue('owner')
    await expect(dialog.getByLabel('Role for Sam')).toHaveCount(0)
  } else {
    assert.equal(result.status(), 200)
    await expect(page.getByText('Access updated')).toBeVisible()
  }
}

async function teamScenario(page, pageUrl) {
  step('local users, groups, projects and restricted links')
  const memberPassword = randomUUID()
  await page.goto(origin + '/admin/users')
  await click(page, 'New local user')
  await page.getByLabel('Display name').fill('Sam')
  await page.getByLabel('Username').fill('sam')
  await page.getByLabel('Password').fill(memberPassword)
  await click(page, 'Create user')
  await expect(button(page, 'Edit Sam')).toBeVisible()
  await click(page, 'Groups')
  await click(page, 'New local group')
  await page.getByLabel('Group name').fill('Editors')
  await page.getByLabel('Add a member').fill('Sam')
  await click(page, /^Sam/)
  await click(page, 'Create group')
  await expect(page.getByText('Editors')).toBeVisible()
  await click(page, 'Projects')
  await page.getByLabel('Project name').fill('Fieldwork')
  await page.getByLabel('Project owner').fill('Ada')
  await click(page, /^Ada/)
  await click(page, 'Create project')
  await click(page, 'Manage')
  await page.getByLabel('Add a person or group').fill('Editors')
  await click(page, /^Editors/)
  const groupRole = page.getByLabel('Role for Editors')
  await expect(groupRole.locator('option[value="owner"]')).toHaveCount(0)
  await groupRole.selectOption('editor')
  await click(page, 'Save access')
  await expect(page.getByText('Access updated')).toBeVisible()
  await page.goto(pageUrl)
  await click(page, 'Share')
  await click(page, 'Links')
  await page.getByLabel('Add a person or group').fill('Editors')
  await click(page, /^Editors/)
  await page.getByRole('combobox', { name: /Content/ }).selectOption('live')
  await click(page, 'Review link')
  await click(page, 'Create link')
  await useAndRevokeLink(page, memberPassword)
  step('two-user revocation clears stale sidebar navigation')
  await page.getByLabel('Select project').selectOption({ label: 'Fieldwork' })
  await expect(main(page).getByRole('heading', { name: 'Fieldwork' })).toBeVisible()
  await createFolder(page, 'Field logs')
  const samContext = await browser.newContext({ viewport })
  try {
    const sam = await tab(samContext)
    await sam.goto(origin)
    await login(sam, 'sam', memberPassword)
    await sam.getByLabel('Select project').selectOption({ label: 'Fieldwork' })
    const samSidebar = sam.getByRole('complementary')
    await expect(samSidebar.getByText('Field logs')).toBeVisible()
    await expect(button(sam, 'Members')).toHaveCount(0)
    step('an Editor creates a folder while an Owner is reviewing the project scope')
    await click(page, 'Members')
    const addSam = async () => {
      await page.getByLabel('Add a person or group').fill('Sam')
      await click(page, /^Sam/)
      await page.getByLabel('Role for Sam').selectOption('owner')
    }
    await addSam()
    await confirmOwners(page, ['Ada'], ['Ada', 'Sam'], 1, sam)
    await sam.reload()
    await expect(samSidebar.getByText('Observing sites')).toBeVisible()
    await expect(button(sam, 'Members')).toHaveCount(0)
    step('grant a second named Owner after refreshing the preview, then remove the individual grant')
    await addSam()
    await confirmOwners(page, ['Ada'], ['Ada', 'Sam'], 2)
    await sam.reload()
    await expect(button(sam, 'Members')).toBeVisible()
    await expect(button(sam, 'Agent activation')).toBeVisible()
    await click(page, 'Members')
    await click(page, 'Remove Sam')
    await confirmOwners(page, ['Ada', 'Sam'], ['Ada'], 2)
    await sam.reload()
    await expect(samSidebar.getByText('Field logs')).toBeVisible()
    await expect(button(sam, 'Members')).toHaveCount(0)
    await page.goto(origin + '/admin/projects')
    await click(page, 'Manage')
    await click(page, 'Remove Editors')
    await click(page, 'Save access')
    await expect(page.getByText('Access updated')).toBeVisible()
    await click(samSidebar, 'Field logs')
    await expect(main(sam).getByRole('alert')).toBeVisible()
    await expect(samSidebar.getByText('Field logs')).toHaveCount(0)
    await expect(sam.getByLabel('Select project').locator('option', { hasText: 'Fieldwork' })).toHaveCount(0)
    assert.deepEqual(failures, [['/api/v1/items', 404, 'not_found']])
    failures.shift()
  } finally {
    await samContext.close()
  }
}
