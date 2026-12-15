import { strict as assert } from 'node:assert'
import { fileURLToPath } from 'node:url'
import { readFile } from 'node:fs/promises'

const example = `<!doctype html>
<html lang="en">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Dark-sky checklist</title>
<style>
  body { margin: 2rem auto; max-width: 42rem; padding: 0 1rem;
         font: 18px/1.6 system-ui; color: #173257 }
  h1 { font: 42px Georgia }
  img { width: 100%; border-radius: 10px }
  label { display: block }
</style>
<h1>Dark-sky checklist</h1>
<img src="./sky.svg" alt="Stars over a mountain ridge">
<p>Before you leave, pack these essentials.</p>
<label><input type="checkbox"> Red headlamp</label>
<label><input type="checkbox"> Warm layers</label>
<label><input type="checkbox"> Spare batteries</label>
</html>`

export async function capture({ page, figure, api, guide, activate }) {
  const button = (name) => page.getByRole('button', { name, exact: true })
  const dialog = page.getByRole('dialog')
  const source = page.getByRole('textbox', { name: 'File contents' })
  const title = 'Dark-sky checklist'
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto('/p/' + guide.page_id)
  await page.frameLocator('iframe').locator('main[data-ready="true"]').waitFor()
  await button('Page actions').click()
  await figure(page, 'editing/mobile', [button('Edit source')])
  await button('Edit source').click()
  await source.waitFor()
  assert.match(await source.inputValue(), /The night sky/)
  await page.setViewportSize({ width: 1180, height: 860 })
  await page.goto('/')
  await page.locator('main .item-link').filter({ hasText: 'Field guides' }).click()
  await button('New page').click()
  const titleField = page.getByLabel('Page title')
  await titleField.fill(title)
  await source.fill(example)
  const summary = page.getByLabel('Change summary')
  await summary.fill('Add an illustrated packing list for evening observations.')
  await figure(page, 'editing/source', [titleField, source, summary])
  const find = page.getByLabel('Find text')
  await find.fill('warm layers')
  await find.press('Enter')
  assert.equal(await source.evaluate((el) => el.value.slice(el.selectionStart, el.selectionEnd)), 'Warm layers')
  await find.fill('')
  await source.fill(example.replace('Warm layers', 'A warm jacket'))
  await source.press('Control+z')
  assert.equal(await source.inputValue(), example)
  await button('Redo').click()
  assert.match(await source.inputValue(), /A warm jacket/)
  await button('Undo').click()
  assert.equal(await source.inputValue(), example)
  const add = page.waitForEvent('filechooser')
  await button('Add files').click()
  await (
    await add
  ).setFiles({
    name: 'sky.svg',
    mimeType: 'image/svg+xml',
    buffer: Buffer.from(
      '<svg xmlns="http://www.w3.org/2000/svg" width="800" height="300">\n  <text x="20" y="100">Choose a field image</text>\n</svg>',
    ),
  })
  const imageFile = page.locator('.file-choice').filter({ hasText: 'sky.svg' })
  await imageFile.waitFor()
  await page.locator('.file-editor strong').filter({ hasText: 'sky.svg' }).waitFor()
  await figure(page, 'editing/replace', [imageFile, button('Replace file')], ['left', 'top'])
  const replace = page.waitForEvent('filechooser')
  await button('Replace file').click()
  page.once('dialog', (confirmation) => confirmation.accept())
  await (await replace).setFiles(fileURLToPath(new URL('../fixtures/field-guide/sky.svg', import.meta.url)))
  await page.waitForFunction(() => document.querySelector('textarea.source').value.includes('circle'))
  await page.locator('.file-choice').filter({ hasText: 'index.html' }).click()
  await button('New file').click()
  await dialog.getByRole('textbox').fill('sky.svg')
  await button('Add file').click()
  await dialog.getByRole('alert').waitFor()
  await figure(page, 'editing/duplicate', [dialog.getByRole('textbox'), dialog.getByRole('alert')])
  await button('Cancel').click()
  await button('Save draft').click()
  await page.locator('small').filter({ hasText: 'Private draft saved' }).waitFor()
  await page.locator('.toast').waitFor({ state: 'hidden' })
  await figure(
    page,
    'editing/saved',
    [page.locator('small').filter({ hasText: 'Private draft saved' }), button('Preview')],
    ['left', 'top'],
  )
  await button('Management menu').click()
  await dialog.getByRole('button', { name: 'Drafts' }).click()
  await button('My drafts').click()
  const entry = page.locator('.draft-row').filter({ hasText: title })
  await entry.waitFor()
  await figure(page, 'editing/resume', [button('My drafts'), entry], ['top', 'left'])
  await entry.click()
  await source.waitFor()
  assert.equal(await source.inputValue(), example)
  await button('Preview').click()
  const preview = dialog.frameLocator('iframe')
  await preview.getByRole('img').evaluate((img) => img.decode())
  const packed = preview.getByLabel('Red headlamp')
  await packed.check()
  await figure(page, 'editing/preview', [preview.locator('label').first(), button('Close dialog')])
  await button('Close dialog').click()
  await figure(page, 'editing/save', [button('Save version'), button('Save and activate')], ['top', 'top'])
  await button('Save version').click()
  await page.waitForURL('**/versions/*')
  await page.locator('.version-detail').waitFor()
  const version = await api('/submissions/' + page.url().split('/').at(-1))
  assert.equal(version.status, 'saved')
  assert.equal(version.active_version, null)
  assert.equal(version.title, title)

  // Activate v1 and let a second writer activate v2 while the private
  // draft stays open. Resolve against both immutable sources.
  const first = await activate(version)
  await page.goto('/p/' + first.page_id + '/edit')
  await source.waitFor()
  await source.fill(example.replace('Warm layers', 'A warm jacket'))
  await button('Save draft').click()
  await page.locator('small').filter({ hasText: 'Private draft saved' }).waitFor()
  const oldId = new URL(page.url()).searchParams.get('draft')
  assert.ok(oldId)
  const live = await api('/pages/' + first.page_id + '/versions', {
    files: [
      { path: 'index.html', text: example.replace('Warm layers', 'Insulated boots') },
      {
        path: 'sky.svg',
        text: await readFile(new URL('../fixtures/field-guide/sky.svg', import.meta.url), 'utf8'),
      },
    ],
    expected_active_version: 1,
  })
  assert.equal((await activate(live)).active_version, 2)
  await source.fill(example.replace('Warm layers', 'A warm jacket and boots'))
  await button('Save draft').click()
  const fresh = button('Save fresh draft')
  await fresh.waitFor()
  assert.ok(await fresh.isDisabled())
  for (const [label, expected] of [
    ['Base v1', 'Warm layers'],
    ['Mine', 'A warm jacket and boots'],
    ['Active v2', 'Insulated boots'],
  ]) {
    await button('Read full ' + label + ' · index.html').click()
    const full = dialog.getByLabel('Full ' + label + ' · index.html')
    await full.filter({ hasText: expected }).waitFor()
    await button('Hide ' + label + ' · index.html').click()
  }
  const mine = dialog.getByRole('radio', { name: 'Keep mine' })
  await mine.check()
  await page.locator('.toast').waitFor({ state: 'hidden' })
  await figure(
    page,
    'editing/resolve',
    [dialog.locator('.version-options'), mine.locator('..'), fresh],
    ['left', 'left', 'right'],
  )
  await fresh.click()
  await dialog.waitFor({ state: 'hidden' })
  const nextId = new URL(page.url()).searchParams.get('draft')
  assert.ok(nextId && nextId !== oldId)
  const rebased = await api('/editor/drafts/' + nextId)
  assert.equal(rebased.status, 'working')
  assert.equal(rebased.base_version, 2)
  assert.equal((await api('/pages/' + first.page_id)).active_version, 2)
  assert.match(await source.inputValue(), /A warm jacket and boots/)
}
