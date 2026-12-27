import { strict as assert } from 'node:assert'
import { readFile } from 'node:fs/promises'

export async function capture({ page, figure, agent, createActive, activate, project, guide }) {
  await page.setViewportSize({ width: 1120, height: 690 })
  const main = page.getByRole('main')
  const sidebar = page.getByRole('complementary', { name: 'Library' })
  const button = (name, scope = page) => scope.getByRole('button', { name, exact: true })
  const dialog = page.getByRole('dialog')
  const frame = page.frameLocator('iframe')
  const field = frame.locator('main[data-ready="true"]')
  const photo = field.getByLabel('Photos')
  const shot = async (name, ...targets) => {
    await page.mouse.move(1082, 670)
    await figure(page, 'library/' + name, targets)
  }
  const clear = async () => {
    await page.locator('.toast').click()
  }
  const fillName = async (name) => {
    await dialog.getByLabel('Name', { exact: true }).fill(name)
  }
  await button('Field guides', main).click()
  await button(guide.title, sidebar).waitFor()
  await shot('folder', button(guide.title, main), button('New folder'), button('Unpin sidebar'))
  await button(guide.title, main).click()
  await photo.fill('6')
  await field.getByRole('button', { name: 'Calculate' }).click()
  await field.getByText(/seconds/).waitFor()
  await button('Unpin sidebar').click()
  assert.equal(await photo.inputValue(), '6')
  await shot(
    'reader',
    button('Field guides', page.getByRole('navigation')),
    button('Version history'),
    button('Focus mode'),
  )
  await button('Focus mode').click()
  await shot('focus', button('Show navigation'))
  await button('Show navigation').click()
  await page.mouse.move(1, 345)
  await button('Pin sidebar').waitFor()
  await shot('sidebar', button('Pin sidebar'), button(guide.title, sidebar))
  await button('Pin sidebar').click()
  assert.equal(await photo.inputValue(), '6')
  await button('Version history').click()
  await figure(
    page,
    'library/history',
    [dialog.getByText('Active', { exact: true }).locator('..'), button('Preview', dialog)],
    ['left', 'bottom'],
  )
  await button('Preview', dialog).click()
  await photo.waitFor()
  await shot('preview', button('Back to current'))
  await button('Back to current').click()
  await photo.waitFor()

  await page.setViewportSize({ width: 412, height: 725 })
  await button('Library').click()
  await button(guide.title, sidebar).waitFor()
  await figure(page, 'library/mobile', [button('Close library'), button(guide.title, sidebar)])
  await button('Close library').click()
  await page.setViewportSize({ width: 1120, height: 690 })

  await button('Field guides', page.getByRole('navigation')).click()
  await button('New folder').click()
  await fillName('Observing logs')
  await shot('new', dialog.getByLabel('Name', { exact: true }), dialog.locator('.actions'))
  await button('Create folder').click()
  await clear()
  await button('Folder actions').click()
  await button('New subfolder').click()
  await fillName('Sky maps')
  await button('Create folder').click()
  await clear()
  await button('Actions for Sky maps', main).click()
  await shot('options', button('Rename', dialog), button('Move to folder', dialog))
  await button('Rename', dialog).click()
  await fillName('Night maps')
  await button('Rename', dialog).click()
  await clear()
  await button('Actions for Night maps', main).click()
  await button('Move to folder', dialog).click()
  await button('Field guides', dialog).click()
  await shot('destination', button('Observing logs', dialog))
  await button('Observing logs', dialog).click()
  await button('Cancel', dialog).click()
  await button('Night maps', main).dragTo(button('Observing logs', main))
  await button('Review changes', dialog).click()
  const affected = dialog.getByText('View affected items', { exact: true })
  await affected.click()
  await shot('move', dialog.locator('.columns'), dialog.locator('details'), dialog.locator('.actions'))
  await button('Move', dialog).click()
  await clear()
  await button('Observing logs', main).click()
  await shot('moved', button('Night maps', main))

  // A second page allows an activation without changing the guide
  // that later chapters use. Keep unsaved reader input through the offer.
  await button('Night maps', main).click()
  await main.getByRole('heading', { name: 'Night maps' }).waitFor()
  const parent_id = new URL(page.url()).pathname.split('/').at(-1)
  const fixture = new URL('../fixtures/field-guide/', import.meta.url)
  const assets = await Promise.all(
    ['styles.css', 'sky.svg'].map(async (path) => ({
      path,
      text: await readFile(new URL(path, fixture), 'utf8'),
    })),
  )
  const files = (time) => [
    ...assets,
    {
      path: 'index.html',
      text:
        '<!doctype html><meta charset="utf-8"><title>Night planner</title><link rel="stylesheet" href="styles.css">' +
        '<main><p class="category">OBSERVING LOGS</p><h1>Night planner</h1>' +
        '<p>Meet at the east ridge at ' +
        time +
        ' for a clear view of the stars.</p>' +
        '<img src="sky.svg" alt="Ridge at night"><p><label>My notes <input style="width:240px"></label></p></main>',
    },
  ]
  const log = await createActive({ project_id: project, parent_id, title: 'Night planner', files: files('8 pm') })
  await page.goto('/p/' + log.page_id)
  const notes = frame.getByLabel('My notes')
  await notes.fill('Bring a tripod')
  const version = await agent('/pages/' + log.page_id + '/versions', {
    expected_active_version: 1,
    files: files('9 pm'),
  })
  await activate(version)
  // Opening and closing search requests current metadata without
  // navigating away from the open document.
  await button('Search').click()
  await dialog.waitFor()
  await page.keyboard.press('Escape')
  await dialog.waitFor({ state: 'hidden' })
  await button('Reload').waitFor()
  assert.equal(await notes.inputValue(), 'Bring a tripod')
  await shot('reload', notes.locator('..'), button('Reload'))
  await button('Reload').click()
  await frame.getByText(/ridge at 9 pm/).waitFor()
  assert.equal(await notes.inputValue(), '')
}
