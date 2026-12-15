import { randomUUID } from 'node:crypto'
import { strict as assert } from 'node:assert'

export async function capture({ page, figure, api, origin }) {
  const button = (name, scope = page) => scope.getByRole('button', { name, exact: true })
  const dialog = page.getByRole('dialog')
  const label = (name) => page.getByLabel(name)
  const select = async (field, name) => {
    await label(field).fill(name)
    await page
      .locator('.results')
      .getByRole('button', { name: new RegExp('^' + name) })
      .click()
  }
  const dismiss = async (msg) => {
    const toast = page.getByRole('status').filter({ hasText: msg })
    await toast.click()
    await toast.waitFor({ state: 'hidden' })
  }
  await page.setViewportSize({ width: 1024, height: 740 })
  await button('Management menu').click()
  await button('Settings').click()
  await button('Users').click()
  await button('Edit Ada').waitFor()
  await button('New local user').click()
  await label('Display name').fill('Ravi Shah')
  await label('Username').fill('ravi')
  // Capture before any password is entered.
  await figure(page, 'teams/user', [
    label('Display name'),
    label('Username'),
    label('Password'),
    label('Site administrator').locator('..'),
  ])
  const password = randomUUID()
  await label('Password').fill(password)
  await button('Create user').click()
  await dismiss('User saved')
  await button('Edit Ravi Shah').waitFor()

  await button('Groups').click()
  await button('New local group').click()
  await label('Group name').fill('Night observers')
  await select('Add a member', 'Ravi Shah')
  await figure(page, 'teams/group', [
    label('Group name'),
    label('Add a member').locator('..'),
    button('Create group'),
  ])
  await button('Create group').click()
  await dismiss('Group saved')
  await button('Projects').click()
  await label('Project name').fill('Night sky')
  await select('Project owner', 'Ada')
  await figure(page, 'teams/project', [
    label('Project name'),
    label('Project owner').locator('..'),
    button('Create project'),
  ])
  await button('Create project').click()
  await dismiss('Shared project created')
  await page.locator('.role-row').filter({ hasText: 'Night sky' }).getByRole('button', { name: 'Manage' }).click()
  await select('Add a person or group', 'Night observers')
  await label('Role for Night observers').selectOption('editor')
  await figure(page, 'teams/members', [
    label('Add a person or group').locator('..'),
    label('Role for Night observers').locator('..'),
    button('Save access'),
  ])
  await button('Save access').click()
  await dismiss('Access updated')
  const project = (await api('/projects')).items.find((row) => row.name === 'Night sky')
  assert(project?.id)
  const grants = await api('/projects/' + project.id + '/members')
  assert(grants.grants.some((row) => row.display_name === 'Night observers' && row.role === 'editor'))
  await label('Select project').selectOption({ label: 'Night sky' })
  await page.getByRole('heading', { name: 'Night sky', exact: true }).waitFor()
  await figure(
    page,
    'teams/switch',
    [label('Select project'), button('Members'), button('Shared with me')],
    ['right', 'bottom', 'right'],
  )

  // Verify the saved grant in a separate browser session.
  const member = await page
    .context()
    .browser()
    .newPage({
      baseURL: origin,
      viewport: { width: 1024, height: 660 },
      locale: 'en-US',
      timezoneId: 'UTC',
      reducedMotion: 'reduce',
    })
  member.setDefaultTimeout(10000)
  await member.goto('/')
  await member.getByLabel('Username').fill('ravi')
  await member.getByLabel('Password').fill(password)
  await button('Sign in', member).click()
  await member.getByLabel('Select project').selectOption({ label: 'Night sky' })
  const role = member.getByText('editor · shared project')
  await role.waitFor()
  assert.equal(await button('Members', member).count(), 0)
  await figure(member, 'teams/editor', [member.getByLabel('Select project'), role])

  await page.goto('/admin/groups')
  await page
    .locator('.role-row')
    .filter({ hasText: 'Night observers' })
    .getByRole('button', { name: 'Members' })
    .click()
  await button('Remove Ravi Shah').click()
  await figure(page, 'teams/impact', [dialog.locator('.notice'), button('Save changes')])
  await page.keyboard.press('Escape')
  await dialog.waitFor({ state: 'hidden' })
  await page.setViewportSize({ width: 410, height: 730 })
  await page.goto('/admin/groups')
  await button('New local group').waitFor()
  await button('Library').click()
  await page.locator('#library').getByText('Field guides', { exact: true }).waitFor()
  await figure(page, 'teams/mobile', [label('Select project'), button('Shared with me')], ['top', 'right'])
  await page.setViewportSize({ width: 1024, height: 940 })
  await page.goto('/projects/' + project.id)
  await button('Members').click()
  await dialog.getByText('Project activity').click()
  const membershipChange = dialog.locator('.audit').filter({ hasText: 'set members' }).first()
  await membershipChange.locator('summary').first().click()
  await membershipChange.getByText('Night observers · editor').waitFor()
  await membershipChange.scrollIntoViewIfNeeded()
  await figure(page, 'teams/activity', [dialog.getByText('Project activity'), membershipChange])
  await page.keyboard.press('Escape')
  await dialog.waitFor({ state: 'hidden' })
  await page.setViewportSize({ width: 1024, height: 740 })
  await button('Members').click()
  // Groups can be Editors but cannot take ownership.
  assert.equal(await label('Role for Night observers').locator('option[value=owner]').count(), 0)
  await select('Add a person or group', 'Ravi Shah')
  await label('Role for Ravi Shah').selectOption('owner')
  await figure(page, 'teams/ownership', [
    label('Role for Ada').locator('..'),
    label('Role for Ravi Shah').locator('..'),
    button('Save access'),
  ])
  await button('Save access').click()
  await dialog
    .locator('small')
    .filter({ hasText: /^[0-9a-f-]{36}$/ })
    .evaluate((el) => (el.style.visibility = 'hidden'))
  await figure(
    page,
    'teams/owners',
    [dialog.getByRole('heading', { name: 'Change project owners?' }), button('Save owner changes')],
    ['left', 'right'],
  )
  await button('Save owner changes').click()
  await dismiss('Access updated')
  assert.equal(
    (await api('/projects/' + project.id + '/members')).grants.filter((row) => row.role === 'owner').length,
    2,
  )
  await member.reload()
  await button('Members', member).waitFor()
  await member.getByText('owner · shared project').waitFor()

  // The administrator controls the team-wide ceiling. It does not grant a
  // credential any permission or override an explicit people-only setting.
  const policyPath = '/projects/' + project.id + '/activation-policy'
  const projectPolicy = () => api(policyPath)
  assert.equal((await projectPolicy()).effective, 'human')
  await button('Agent activation', member).click()
  const form = member.getByRole('dialog')
  const choice = form.getByLabel('Agent activation policy')
  await choice.selectOption('allow')
  await figure(
    member,
    'teams/blocked',
    [choice, form.locator('.notice'), button('Save policy', form)],
    ['left', 'left', 'right'],
  )
  await button('Save policy', form).click()
  await form.waitFor({ state: 'hidden' })
  const blocked = await projectPolicy()
  assert.equal(blocked.policy, 'allow')
  assert.equal(blocked.effective, 'human')
  assert.equal(blocked.team_blocked, true)
  await page.goto('/admin/site')
  const allow = label('Allow agent activation in shared projects')
  await allow.check()
  await figure(page, 'teams/policy', [allow.locator('..'), button('Save activation policy')], ['left', 'right'])
  const saved = page.waitForResponse(
    (r) => r.request().method() === 'PUT' && r.url().endsWith('/admin/activation-policy'),
  )
  await button('Save activation policy').click()
  assert.equal((await saved).status(), 200)
  assert.equal((await projectPolicy()).effective, 'allow')
  await member.reload()
  await button('Agent activation', member).click()
  await form.getByText(/Current policy · People and authorized agents/).waitFor()
  await choice.selectOption('human')
  await button('Save policy', form).click()
  await form.waitFor({ state: 'hidden' })
  assert.equal((await projectPolicy()).effective, 'human')
  await member.close()

  // Ada checks the warning about lowering her role, then backs out.
  // Check the persisted roles after cancelling the action.
  await page.goto('/projects/' + project.id)
  await button('Members').click()
  await label('Role for Ada').selectOption('editor')
  await button('Save access').click()
  await dialog
    .locator('small')
    .filter({ hasText: /^[0-9a-f-]{36}$/ })
    .evaluate((el) => (el.style.visibility = 'hidden'))
  await figure(
    page,
    'teams/demote',
    [dialog.locator('.notice.error'), button('Back', dialog), button('Save owner changes')],
    ['left', 'bottom', 'right'],
  )
  await button('Back', dialog).click()
  await page.keyboard.press('Escape')
  await dialog.waitFor({ state: 'hidden' })
  assert.equal(
    (await api('/projects/' + project.id + '/members')).grants.filter((row) => row.role === 'owner').length,
    2,
  )
}
