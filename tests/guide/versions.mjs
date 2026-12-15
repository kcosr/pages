import { strict as assert } from 'node:assert'
import { readFile, readdir } from 'node:fs/promises'

export async function capture({ page, figure, api, agent, guide, folder, project }) {
  const button = (name, scope = page) => scope.getByRole('button', { name, exact: true })
  const dialog = page.getByRole('dialog')
  const photo = new URL('../fixtures/field-guide/', import.meta.url)
  const files = await Promise.all(
    (await readdir(photo)).map(async (path) => ({
      path,
      text: path === 'data.json' ? '{"exposure":20}\n' : await readFile(new URL(path, photo), 'utf8'),
    })),
  )
  const base = '/pages/' + guide.page_id
  const version = await agent(base + '/versions', {
    files,
    expected_active_version: 1,
    message: 'Use 20 seconds for each exposure in the calculator.',
  })
  assert.equal(version.status, 'saved')
  assert.equal(version.version_no, 2)
  assert.equal((await api(base)).active_version, 1)
  await page.setViewportSize({ width: 390, height: 844 })
  await button('Management menu').click()
  await figure(page, 'versions/mobile', [button('Drafts', dialog)])
  await button('Drafts', dialog).click()
  const entry = page.locator('.draft-row').filter({ hasText: 'Use 20 seconds' })
  await entry.waitFor()
  await page.setViewportSize({ width: 1180, height: 680 })
  await figure(page, 'versions/find', [button('Inactive versions'), entry])
  await entry.click()
  // Editors can reach a saved version from an active page and preview
  // it through history. The active calculator must still use v1.
  const row = (n) => dialog.locator('.version-row').filter({ has: page.getByText('v' + n, { exact: true }) })
  await button('Open current').click()
  const current = page.frameLocator('iframe').locator('main[data-ready="true"]')
  await current.waitFor()
  await current.getByRole('button', { name: 'Calculate' }).click()
  await current.getByText('45 seconds', { exact: true }).waitFor()
  await figure(
    page,
    'versions/reader',
    [current.getByText('45 seconds', { exact: true }), button('Inactive')],
    ['left', 'bottom'],
  )
  await button('Inactive').click()
  await page.waitForURL(version.version_url)
  await button('Version history').click()
  await button('Preview', row(2)).click()
  const dormant = dialog.frameLocator('iframe').locator('main[data-ready="true"]')
  await dormant.waitFor()
  await dormant.getByRole('button', { name: 'Calculate' }).click()
  await dormant.getByText('60 seconds', { exact: true }).waitFor()
  await button('Close dialog').click()
  await button('Close dialog').click()
  const summary = page.locator('summary').filter({ hasText: 'data.json' })
  await summary.click()
  const diff = page.locator('pre.diff').filter({ hasText: '"exposure":20' })
  await diff.waitFor()
  await page.setViewportSize({ width: 1180, height: 1040 })
  await figure(
    page,
    'versions/compare',
    [
      page.locator('.version-detail small').filter({ hasText: 'Based on v' }).locator('..'),
      summary,
      button('Preview'),
    ],
    ['left', 'left', 'left'],
  )
  await page.setViewportSize({ width: 1152, height: 940 })
  await button('Preview').click()
  const preview = dialog.frameLocator('iframe')
  await preview.locator('main[data-ready="true"]').waitFor()
  await preview.getByRole('button', { name: 'Calculate' }).click()
  const amount = preview.getByText('60 seconds', { exact: true })
  await amount.waitFor()
  await figure(page, 'versions/preview', [amount, button('Close dialog')])
  await button('Close dialog').click()
  await summary.click()
  await figure(
    page,
    'versions/audience',
    [page.locator('.version-audience'), button('Activate')],
    ['left', 'right'],
  )
  await button('Activate').click()
  await figure(page, 'versions/activate', [dialog.getByText(/Readers will see v2/), button('Activate v2')])
  await button('Activate v2').click()
  const field = page.frameLocator('iframe').locator('main[data-ready="true"]')
  await field.waitFor()
  assert.equal((await api(base)).active_version, 2)
  await page.locator('.toast').waitFor({ state: 'hidden' })
  await button('Version history').click()
  await row(2).getByText('Active', { exact: true }).waitFor()
  await figure(
    page,
    'versions/history',
    [row(2).locator('.row').first(), button('Compare', row(1)), button('Activate', row(1))],
    ['left', 'bottom', 'bottom'],
  )
  await button('Compare', row(2)).click()
  const from = dialog.getByLabel('From version')
  const to = dialog.getByLabel('To version')
  await from.selectOption('1')
  await to.selectOption('2')
  await button('changed · data.json').click()
  await diff.waitFor()
  await figure(
    page,
    'versions/pair',
    [from, to, diff, button('Back to history')],
    ['left', 'right', 'left', 'left'],
  )
  await button('Back to history').click()
  await button('Withdraw', row(1)).click()
  await dialog.getByRole('textbox').fill('This package contains private notes.')
  await figure(page, 'versions/withdraw', [dialog.locator('.notice'), button('Withdraw package')])
  await button('Cancel').click()
  await button('Activate', row(1)).click()
  await figure(page, 'versions/rollback', [dialog.getByText(/Readers will see v1/), button('Activate v1')])
  await button('Activate v1').click()
  await field.waitFor()
  await field.getByRole('button', { name: 'Calculate' }).click()
  await field.getByText('45 seconds', { exact: true }).waitFor()
  assert.equal((await api(base)).active_version, 1)
  const { items } = await api(base + '/activations')
  assert.deepEqual(
    items.map((item) => item.version_no),
    [1, 2, 1],
  )
  assert.equal((await api(base + '/versions')).items.length, 2)
  await page.locator('.toast').waitFor({ state: 'hidden' })
  await button('Version history').click()
  await row(1).getByText('Active', { exact: true }).waitFor()
  await button('Activation timeline').click()
  const event = (n) => dialog.locator('.block').filter({ hasText: 'Activation ' + n })
  await figure(
    page,
    'versions/timeline',
    [button('Activation timeline'), event(3), event(1)],
    ['right', 'left', 'left'],
  )
  await button('Versions', dialog).click()
  await button('Details', row(2)).click()
  await button('Edit a copy').click()
  await page.locator('.file-choice').filter({ hasText: 'data.json' }).click()
  assert.equal(JSON.parse(await page.getByLabel('File contents').inputValue()).exposure, 20)

  // Check the full files before and after a competing activation.
  const notes = Array.from({ length: 180 }, (_, i) => ({ photo: i + 1, exposure: 20 }))
  const text = JSON.stringify({ exposure: 20, notes, total: 3600 }, null, 2)
  const longer = await agent(base + '/versions', {
    files: files.map((f) => (f.path === 'data.json' ? { path: f.path, text } : f)),
    expected_active_version: 1,
    message: 'Include the full observing log.',
  })
  assert.equal(longer.version_no, 3)
  await page.goto(longer.version_url)
  await summary.filter({ hasText: 'Partial preview' }).click()
  await button('Read full version file').waitFor()
  await summary.locator('..').evaluate((el) => el.scrollIntoView({ block: 'center' }))
  await figure(
    page,
    'versions/partial',
    [summary, button('Read full active file'), button('Read full version file')],
    ['left', 'left', 'left'],
  )
  await button('Read full active file').click()
  await page.getByLabel('Full active file').filter({ hasText: '"exposure":15' }).waitFor()
  await button('Read full version file').click()
  assert.equal(await page.getByLabel('Full version file').textContent(), text)
  await summary.click()
  await button('Activate').click()
  await api(base + '/activations', { version_no: 2, expected_activation: 3 })
  await button('Activate v3').click()
  const expired = dialog.getByRole('alert')
  await expired.waitFor()
  await expired.locator('small').evaluate((el) => (el.style.visibility = 'hidden'))
  await figure(page, 'versions/stale', [expired])
  const refreshed = page.waitForResponse((r) =>
    r.url().endsWith('/submissions/' + longer.submission_id + '/version'),
  )
  await button('Try again').click()
  await refreshed
  await page.getByText(/Based on v1 · Active v2/).waitFor()
  await button('Activate').click()
  await dialog.getByText(/active version has changed/).waitFor()
  await button('Cancel').click()
  await button('Discard version').click()
  await figure(page, 'versions/discard', [
    dialog.getByText(/will no longer be available/),
    button('Discard version', dialog),
  ])
  await button('Discard version', dialog).click()
  await page.waitForURL('**/drafts')
  assert.equal((await api(base)).active_version, 2)

  // A discarded first version has no reader address. Its Owner can still
  // find the page and move it to Trash from the Discarded tab.
  const unused = await agent('/pages', {
    project_id: project,
    parent_id: folder,
    title: 'Practice notebook',
    files,
  })
  await page.goto(unused.version_url)
  await button('Discard version').click()
  await button('Discard version', dialog).click()
  await button('Discarded').click()
  await page.locator('.draft-row').filter({ hasText: 'Practice notebook' }).click()
  await button('Move to Trash').click()
  await button('Review changes', dialog).click()
  await button('Move to Trash', dialog).click()
  await page.waitForURL('**/drafts')
}
