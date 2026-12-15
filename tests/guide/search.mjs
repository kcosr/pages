import { strict as assert } from 'node:assert'

export async function capture({ page, figure, api, guide }) {
  await page.setViewportSize({ width: 1080, height: 700 })
  const main = page.getByRole('main')
  const sidebar = page.getByRole('complementary', { name: 'Library' })
  const button = (name, scope = page) => scope.getByRole('button', { name, exact: true })
  const shot = async (name, ...targets) => {
    await page.mouse.move(1060, 680)
    await figure(page, 'search/' + name, targets)
  }
  const settings = await api('/admin/settings')
  const initial = settings.index_text
  const filter = sidebar.getByLabel('Filter titles')
  await filter.fill('Webb')
  await filter.blur()
  await shot(
    'titles',
    sidebar.locator('label.filter'),
    sidebar.locator('.tree-hit').filter({ hasText: 'Through Webb’s eyes' }),
    button('Search'),
  )
  await filter.press('Escape')
  await button('Field guides', main).click()
  await button('Through Webb’s eyes', main).waitFor()
  await button('Search').click()
  const search = page.getByLabel('Search the library')
  const where = page.getByLabel('Search in', { exact: true })
  const type = page.getByLabel('Type', { exact: true })
  await search.fill('Webb')
  await where.selectOption('folder')
  await type.selectOption('page')
  await search.blur()
  const result = main.locator('.item-link').filter({ hasText: 'Through Webb’s eyes' })
  await result.waitFor()
  await shot('results', main.locator('.big-search'), where.locator('..'), result, button('Copy search link', main))
  await search.press('ArrowDown')
  assert(await result.evaluate((el) => el === document.activeElement))
  await page.keyboard.press('Enter')
  await page.frameLocator('iframe').locator('main[data-ready="true"]').waitFor()
  await page.goBack()
  await result.waitFor()
  assert.equal(await where.inputValue(), 'folder')
  assert.equal(await type.inputValue(), 'page')
  await search.fill('exposure')
  await main.getByText('No matches', { exact: true }).waitFor()
  await search.blur()
  await shot('none', main.locator('.big-search'), main.getByRole('heading', { name: 'No matches' }))
  await page.setViewportSize({ width: 1080, height: 970 })
  await button('Management menu').click()
  await button('Settings').click()
  const check = page.getByRole('checkbox', { name: /Index active page text/ })
  await check.check()
  await button('Save site settings').scrollIntoViewIfNeeded()
  await shot('settings', check.locator('..'), button('Save site settings'))
  if (!initial) {
    await button('Save site settings').click()
    await page.locator('.toast').click()
  }
  // Wait for actual server backfill rather than relying on elapsed time.
  const deadline = Date.now() + 40000
  while (true) {
    const result = await api('/search?q=exposure&include_text=true')
    if (result.items.some((row) => row.id === guide.page_id && row.match_reason === 'body')) break
    assert(Date.now() < deadline, 'Index backfill did not find field guide text')
    await new Promise((resolve) => setTimeout(resolve, 350))
  }
  await page.setViewportSize({ width: 1080, height: 700 })
  await page.goto('/p/' + guide.page_id)
  const photos = page.frameLocator('iframe').locator('main[data-ready="true"]').getByLabel('Photos')
  await photos.fill('8')
  await button('Search').click()
  const dialog = page.getByRole('dialog')
  await dialog.getByRole('searchbox').fill('exposure')
  const include = dialog.getByLabel('Include page text')
  await include.check()
  const excerpt = dialog.locator('.excerpt').filter({ hasText: 'exposure' })
  await excerpt.waitFor()
  await shot('text', include.locator('..').locator('..'), excerpt.locator('..').locator('..'))
  await page.keyboard.press('Escape')
  assert.equal(await photos.inputValue(), '8')
  if (!initial) {
    const { access_version, allow_api_tokens, public_links, allow_empty_trash } = await api('/admin/settings')
    await api(
      '/admin/settings',
      { access_version, allow_api_tokens, public_links, allow_empty_trash, index_text: false },
      'PUT',
    )
  }
}
