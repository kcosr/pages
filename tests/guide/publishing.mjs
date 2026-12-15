import { strict as assert } from 'node:assert'
import { execFile } from 'node:child_process'
import { cp, readFile, writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import { createInterface } from 'node:readline'
import { fileURLToPath } from 'node:url'
import { promisify } from 'node:util'

const guideDirectory = fileURLToPath(new URL('../fixtures/field-guide/', import.meta.url))
const run = promisify(execFile)

async function signIn(page, env) {
  const args = ['login', '--scope', 'browse,source,submit,activate', '--no-browser', '--json']
  const runLogin = run(process.env.PAGES_BINARY, args, { env, timeout: 30000 })
  // Never put a failed login's stderr or authorization URL in a test report.
  const completed = runLogin.then(
    ({ stdout }) => JSON.parse(stdout),
    () => null,
  )
  const lines = createInterface({ input: runLogin.child.stderr })
  try {
    for await (const line of lines) {
      if (!line.startsWith(env.PAGES_URL + '/oauth/authorize?')) continue
      await page.goto(line).catch(() => assert.fail('CLI authorization page did not load'))
      await page.getByRole('heading', { name: 'Connect Pages CLI to Pages?' }).waitFor()
      const callback = new URL(new URL(line).searchParams.get('redirect_uri'))
      await page.getByRole('button', { name: 'Allow access' }).click()
      // The CLI can finish its exchange before Chromium commits the callback.
      // Wait for both before navigating to the submission in this same tab.
      await page
        .waitForURL((url) => url.origin === callback.origin && url.pathname === callback.pathname)
        .catch(() => assert.fail('The CLI callback did not load'))
      const login = await completed
      assert(login?.logged_in && login.origin === env.PAGES_URL, 'CLI authorization failed')
      return
    }
    assert.fail('No CLI authorization URL')
  } finally {
    lines.close()
    if (runLogin.child.exitCode === null) runLogin.child.kill()
  }
}

export async function capture({ page, project, folder, figure, origin, api }) {
  const button = (name) => page.getByRole('button', { name, exact: true })
  await page.goto('/new?project=' + project + '&folder=' + folder)
  const title = page.getByLabel('Page title')
  await title.fill('Night sky workbook')
  page.once('dialog', (dialog) => dialog.accept())
  await page.locator('input[aria-label="Import folder"]').setInputFiles(guideDirectory)
  await page.locator('.file-choice').filter({ hasText: 'stars.js' }).waitFor()
  await page.locator('.file-choice').filter({ hasText: 'index.html' }).click()
  await page.getByLabel('Change summary').fill('Add the night sky photograph calculator')
  await figure(
    page,
    'publishing/folder',
    [title, button('Import folder'), button('Preview')],
    ['left', 'bottom', 'top'],
  )
  await button('Save draft').click()
  await page.getByRole('status').filter({ hasText: 'Private draft saved' }).waitFor()
  await button('Save and activate').click()
  const dialog = page.getByRole('dialog')
  await figure(page, 'publishing/activate', [dialog.getByRole('button', { name: 'Save and activate' })])
  await button('Cancel').click()
  await button('Discard draft').click()
  await page.getByRole('dialog').getByRole('button', { name: 'Discard draft' }).click()
  await page.waitForURL('**/drafts')
  const env = {
    HOME: process.env.PAGES_FIXTURE_TMP,
    XDG_STATE_HOME: process.env.PAGES_FIXTURE_TMP,
    PAGES_URL: origin,
  }
  await signIn(page, env)
  const cli = async (...args) => {
    const { stdout } = await run(process.env.PAGES_BINARY, [...args, '--json'], { env })
    return JSON.parse(stdout)
  }
  const first = await cli('create-page', guideDirectory, '--name', 'Night sky atlas', '--parent', folder)
  assert.equal(first.status, 'saved')
  assert.equal(first.active_version, null)
  assert.equal(first.activation_no, 0)
  const pageId = first.page_id
  const activate = (version, previous) =>
    cli(
      'activate-version',
      '--page',
      pageId,
      '--version',
      String(version),
      '--expected-activation',
      String(previous),
    )
  // Even an activated scope needs permission at the destination.
  await assert.rejects(activate(1, 0), (e) => /activation_denied/.test(e.stdout + e.stderr))
  await page.goto(first.version_url)
  await button('Activate').click()
  await button('Activate v1').click()
  await page.frameLocator('iframe').locator('main[data-ready="true"]').waitFor()
  assert.equal((await cli('get', '--page', pageId)).active_version, 1)
  const next = join(process.env.PAGES_FIXTURE_TMP, 'observer')
  await cp(guideDirectory, next, { recursive: true })
  const html = join(next, 'index.html')
  await writeFile(html, (await readFile(html, 'utf8')).replace('The night sky', 'A guide to the night sky'))
  const second = await cli(
    'create-version',
    next,
    '--page',
    pageId,
    '--expected-active-version',
    '1',
    '--message',
    'Update the calculator heading for the next observing session',
  )
  assert.equal(second.status, 'saved')
  assert.equal(second.active_version, 1)
  assert.equal(second.version_no, 2)
  const versions = await cli('list-versions', '--page', pageId)
  assert.deepEqual(
    versions.items.map((v) => v.version_no),
    [2, 1],
  )
  assert.equal(versions.items[0].activation_no, 1)
  await page.goto(second.version_url)
  await figure(
    page,
    'publishing/receipt',
    [
      page.getByText('Inactive', { exact: true }),
      page.getByText(/Based on v1/).locator('..'),
      page.locator('.version-audience'),
    ],
    ['right', 'left', 'left'],
  )
  await page.goto('/folders/' + folder)
  await button('Folder actions').click()
  await button('Agent activation').click()
  await dialog.getByLabel('Agent activation policy').selectOption('allow')
  await figure(page, 'publishing/policy', [dialog.getByLabel('Agent activation policy'), button('Save policy')])
  await button('Save policy').click()
  await dialog.waitFor({ state: 'hidden' })
  const active = await activate(2, versions.items[0].activation_no)
  assert.equal(active.status, 'active')
  assert.equal(active.active_version, 2)
  assert.equal(active.activation_no, 2)
  await page.goto(active.viewer_url)
  await page.frameLocator('iframe').getByRole('heading', { name: 'A guide to the night sky' }).waitFor()
  assert.deepEqual(await cli('receipt', '--operation', second.operation_id), second)
  assert.equal((await cli('status', '--submission', second.submission_id)).status, 'active')
  const later = await cli('create-version', guideDirectory, '--page', pageId, '--expected-active-version', '2')
  assert.equal(later.status, 'saved')
  assert.equal((await cli('logout')).logged_in, false)
  assert.equal((await api('/submissions/' + later.submission_id + '/version')).can_activate, true)
  assert.equal((await api('/pages/' + pageId)).active_version, 2)
}
