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
  const args = ['login', '--scope', 'browse,submit,publish', '--no-browser', '--json']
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
  await button('Request review').click()
  await figure(page, 'publishing/submit', [page.getByRole('dialog').locator('.actions')])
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
  const published = await cli('publish', guideDirectory, '--name', 'Night sky atlas', '--parent', folder)
  assert.equal(published.status, 'published')
  const next = join(process.env.PAGES_FIXTURE_TMP, 'observer')
  await cp(guideDirectory, next, { recursive: true })
  const html = join(next, 'index.html')
  await writeFile(html, (await readFile(html, 'utf8')).replace('The night sky', 'A guide to the night sky'))
  const proposal = await cli(
    'publish',
    next,
    '--page',
    published.page_id,
    '--expected-revision',
    '1',
    '--message',
    'Review the calculator before the next observing session',
  )
  assert.equal(proposal.status, 'pending')
  assert.deepEqual(await cli('receipt', '--operation', proposal.operation_id), proposal)
  await page.goto(proposal.review_url)
  await figure(page, 'publishing/receipt', [
    page.getByText('pending', { exact: true }),
    page.getByText(/Based on v1/).locator('..'),
    page.locator('.review-audience'),
  ])
  assert.equal((await cli('logout')).logged_in, false)
  assert.equal((await api('/submissions/' + proposal.submission_id + '/review')).can_publish, true)
}
