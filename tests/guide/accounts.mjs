import assert from 'node:assert/strict'

export async function capture({ page, figure, origin, api, project, guide }) {
  const button = (name) => page.getByRole('button', { name, exact: true })
  const click = (name) => button(name).click()
  const label = (name) => page.getByLabel(name, { exact: true })
  const panel = page.getByRole('dialog')
  const picture = (name, ...items) => figure(page, 'accounts/' + name, items)

  await page.setViewportSize({ width: 940, height: 740 })
  await click('Unpin sidebar')
  await click('Management menu')
  await picture('menu', button('Account and tokens'), button('Settings'), button('Sign out · Ada'))
  await click('Account and tokens')
  await page.setViewportSize({ width: 940, height: 1000 })
  await page.getByText('Guide', { exact: true }).waitFor()
  await page.locator('summary', { hasText: 'Change password' }).click()
  const fields = page.locator('input[type=password]')
  assert.equal(await fields.count(), 2)
  for (const input of await fields.all()) assert.equal(await input.inputValue(), '')
  await picture('password', label('Current password'), label('New password'), button('Change password'))
  await page.locator('summary', { hasText: 'Change password' }).click()

  const storage = page.locator('summary', { hasText: 'Storage and uploads' })
  await storage.click()
  await click('Refresh storage')
  await page.getByText(/Reserved for uploads/).waitFor()
  await picture('storage', storage, page.getByText(/Reserved for uploads/), button('Refresh storage'))
  await storage.click()
  await page.setViewportSize({ width: 940, height: 840 })
  await click('New token')
  await label('Token name').fill('Field guide updates')
  await label('Read source and version history').check()
  await label('Save versions').check()
  await picture(
    'permissions',
    label('Token name'),
    label('Expiry in days'),
    panel.getByRole('group', { name: 'Permissions' }),
    button('Create token'),
  )
  await click('Create token')
  const input = label('API token')
  await input.waitFor()
  // Replace the entire rendered input before capture. Never copy, retrieve or
  // log the live credential. Revoke it immediately after closing the dialog.
  await input.evaluate((node) => {
    const masked = document.createElement('input')
    masked.className = node.className
    masked.setAttribute('aria-label', 'API token')
    masked.value = '••••••••  Hidden for this guide'
    masked.readOnly = true
    node.replaceWith(masked)
  })
  assert(await input.evaluate((node) => node.value === '••••••••  Hidden for this guide'))
  await picture('copy', button('Copy'), button('Done'))
  await click('Done')
  const row = page.locator('.credential-row').filter({ hasText: 'Field guide updates' })
  await row.getByText(/Read source and version history/).waitFor()
  await row.getByRole('button', { name: 'Revoke' }).click()
  await picture('revoke', panel.locator('label'), button('Revoke token'))
  const revoke = page.waitForResponse((r) => r.url().endsWith('/revoke'))
  await click('Revoke token')
  assert.equal((await revoke).status(), 200)
  await row.getByText(/^Revoked /).waitFor()
  assert.equal(await row.getByRole('button', { name: 'Revoke' }).count(), 0)
  await page.reload()
  await page.setViewportSize({ width: 940, height: 1000 })
  await row.getByText(/^Revoked /).waitFor()
  await picture('account', button('New token'), row, page.locator('summary', { hasText: 'Change password' }))

  await click('Management menu')
  await click('Settings')
  assert.equal(await button('Save activation policy').count(), 0)
  await page.setViewportSize({ width: 940, height: 940 })
  const settings = page.locator('form').filter({ has: page.getByRole('heading', { name: 'Site settings' }) })
  const toggles = settings.locator('label')
  await settings.scrollIntoViewIfNeeded()
  await picture(
    'site',
    toggles.nth(0),
    toggles.nth(1),
    toggles.nth(2),
    toggles.nth(3),
    button('Save site settings'),
  )
  await page.setViewportSize({ width: 940, height: 640 })
  await click('Activity')
  const entry = page.locator('details.audit').first()
  await entry.locator(':scope > summary').waitFor()
  await picture(
    'activity',
    page.getByRole('navigation', { name: 'Settings' }),
    entry.locator(':scope > summary'),
    button('Refresh activity'),
  )
  await click('Diagnostics')
  const hash = page.locator('code.build-digest')
  await hash.waitFor()
  assert.match(await hash.innerText(), /^[0-9a-f]{64}$/)
  const refresh = page.waitForResponse((r) => r.url().endsWith('/api/v1/admin/diagnostics'))
  await click('Refresh diagnostics')
  assert.equal((await refresh).status(), 200)
  await page.getByText('Ready', { exact: true }).waitFor()
  await picture('diagnostics', hash, page.locator('dl.dependencies'), button('Refresh diagnostics'))

  // In a personal project only its Owner opts in. Exercise the nearest
  // override, inherited value and reset independently of an administrator.
  const policy = panel.getByRole('combobox', { name: 'Agent activation policy' })
  const projectPolicy = '/projects/' + project + '/activation-policy'
  const pagePolicy = '/items/' + guide.page_id + '/activation-policy'
  assert.equal((await api(projectPolicy)).effective, 'human')
  await page.goto('/projects/' + project)
  await click('Agent activation')
  await policy.selectOption('allow')
  await picture('policy', policy, button('Save policy'))
  await click('Save policy')
  await panel.waitFor({ state: 'hidden' })
  assert.equal((await api(pagePolicy)).effective, 'allow')
  await page.goto('/p/' + guide.page_id)
  await click('Page actions')
  await click('Agent activation')
  assert.equal(await policy.inputValue(), 'inherit')
  await policy.selectOption('human')
  await picture('override', policy, button('Save policy'))
  await click('Save policy')
  await panel.waitFor({ state: 'hidden' })
  assert.equal((await api(pagePolicy)).effective, 'human')
  await click('Page actions')
  await click('Agent activation')
  await policy.selectOption('inherit')
  await click('Save policy')
  await panel.waitFor({ state: 'hidden' })
  assert.equal((await api(pagePolicy)).effective, 'allow')
  await page.goto('/projects/' + project)
  await click('Agent activation')
  await policy.selectOption('human')
  await click('Save policy')
  await panel.waitFor({ state: 'hidden' })
  assert.equal((await api(pagePolicy)).effective, 'human')

  // Suspending manual access hides issuance, preserves the audit trail and
  // blocks use of the already-issued fixture token. Verify that it resumes.
  const checkToken = async () => {
    const result = await fetch(origin + '/api/v1/projects', {
      headers: { Authorization: 'Bearer ' + process.env.PAGES_TOKEN },
    })
    await result.body?.cancel()
    return result.status
  }
  for (const enabled of [false, true]) {
    await page.goto('/admin/site')
    const toggle = page.getByRole('checkbox', { name: /Allow API tokens/ })
    await toggle.setChecked(enabled)
    let impact
    page.once('dialog', (dialog) => {
      impact = dialog.message()
      return dialog.accept()
    })
    const saved = page.waitForResponse(
      (r) => r.url().endsWith('/api/v1/admin/settings') && r.request().method() === 'PUT',
    )
    await click('Save site settings')
    assert.match(impact, enabled ? /Restore access for 1 unexpired API token/ : /Block 1 active API token/)
    assert.equal((await saved).status(), 200)
    await page.goto('/account')
    await row.getByText(/^Revoked /).waitFor()
    assert.equal(await button('New token').count(), Number(enabled))
    const status = await checkToken()
    assert(enabled ? status === 200 : [401, 403].includes(status), 'Manual token policy did not apply')
  }
  await click('Management menu')
  await click('Sign out · Ada')
  await label('Username').waitFor()
}
