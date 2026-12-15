import { strict as assert } from 'node:assert'
import { randomUUID } from 'node:crypto'

export async function capture({ page, figure, api, guide, origin, agent, createActive, project }) {
  const viewport = { width: 1080, height: 880 }
  await page.setViewportSize(viewport)
  const settings = await api('/admin/settings')
  const publicSetting = async (enabled) => {
    const { access_version, allow_api_tokens, index_text, allow_empty_trash } = await api('/admin/settings')
    await api(
      '/admin/settings',
      { access_version, allow_api_tokens, index_text, allow_empty_trash, public_links: enabled },
      'PUT',
    )
  }
  const user = 'mira.chen'
  const display = 'Mira Chen'
  const group = 'Sky readers'
  const password = randomUUID()
  const reader = await api('/admin/users', {
    display_name: display,
    local_login: user,
    password,
    administrator: false,
  })
  const sky = await api('/admin/groups', { display_name: group, member_ids: [reader.id] })
  if (!settings.public_links) await publicSetting(true)
  const button = (name, scope = page) => scope.getByRole('button', { name, exact: typeof name === 'string' })
  const dialog = page.getByRole('dialog')
  const pick = async (name, label = 'Add a person or group') => {
    await dialog.getByLabel(label).fill(name)
    await button(new RegExp('^' + name), dialog).click()
  }
  const shot = async (name, ...targets) => {
    await page.mouse.move(1050, 760)
    await figure(page, 'sharing/' + name, targets)
  }
  const save = async () => {
    await button('Save access').click()
    await page.locator('.toast').click()
  }
  const newReader = async () => {
    const tab = await page
      .context()
      .browser()
      .newPage({
        baseURL: origin,
        viewport: { width: 980, height: 700 },
        locale: 'en-US',
        timezoneId: 'UTC',
        reducedMotion: 'reduce',
      })
    tab.setDefaultTimeout(8000)
    return tab
  }
  const login = async (tab) => {
    await tab.getByLabel('Username').fill(user)
    await tab.getByLabel('Password').fill(password)
    await button('Sign in', tab).click()
  }
  const useLink = async (tab) => {
    // Keep raw sharing URLs out of logs and the screen captures.
    const secret = dialog.getByLabel('Sharing link')
    const url = await secret.inputValue()
    assert(url.startsWith(origin + '/s#'))
    try {
      await tab.goto(url)
    } catch {
      throw new Error('Could not open the fixture link')
    }
    await tab.waitForURL(origin + '/s')
  }
  const ready = async (tab) => {
    await tab.frameLocator('iframe').locator('main[data-ready="true"]').waitFor()
  }
  const revoke = async (row) => {
    page.once('dialog', (d) => d.accept())
    await button('Revoke', row).click()
    await row.getByText('Revoked', { exact: true }).waitFor()
  }
  await page.goto('/p/' + guide.page_id)
  await ready(page)
  await shot('toolbar', button('Share'), button('Page actions'))
  await button('Share').click()
  await pick(group)
  await dialog.getByLabel('Role for ' + group).waitFor()
  await shot('grant', button('Library access'), dialog.locator('.role-row'), button('Save access'))
  await save()
  await button('Share').click()
  await dialog.getByText('Why can they see this?').click()
  await pick(display, "Check a person's current access")
  const sources = dialog.locator('.block').filter({ hasText: 'Effective role' })
  await sources.getByText(group, { exact: false }).waitFor()
  await shot('sources', dialog.getByText('Why can they see this?'), sources)
  await button('Close dialog').click()
  const recipient = await newReader()
  await recipient.goto('/')
  await login(recipient)
  await button('Shared with me', recipient).click()
  const granted = recipient.getByRole('main').locator('.item-link').filter({ hasText: 'Through Webb’s eyes' })
  await granted.waitFor()
  await figure(recipient, 'sharing/shared', [button('Shared with me', recipient), granted])
  await button(/^Actions for Through/, recipient).click()
  await button('Why can I see this?', recipient).click()
  await recipient.getByText('Effective role · viewer').waitFor()
  await recipient.close()

  // Remove browse rights before demonstrating that a link alone works.
  await button('Share').click()
  await button('Remove ' + group).click()
  await save()
  await button('Share').click()
  await button('Links').click()
  await pick(group)
  const audience = dialog.getByLabel('Who can use the link')
  const content = dialog.getByLabel('Content', { exact: false })
  const expires = dialog.getByLabel('Expiry (local time)', { exact: true })
  await content.selectOption('live')
  await dialog.getByLabel('No expiry', { exact: true }).check()
  await dialog.getByText(group + ' · group').waitFor()
  await shot('restricted', audience, content, dialog.getByLabel('No expiry').locator('..'), button('Review link'))
  await button('Review link').click()
  await dialog.getByText('Mira Chen', { exact: true }).waitFor()
  await shot(
    'audience',
    dialog.getByText(/Only selected recipients/).locator('..'),
    dialog.getByText(/Live ·/),
    dialog.getByText(/No expiry ·/),
    button('Create link'),
  )
  await button('Create link').click()
  const restricted = await newReader()
  await useLink(restricted)
  // Render an inert mask before any screenshot of the one-time disclosure.
  await dialog.getByLabel('Sharing link').evaluate((input) => {
    input.type = 'password'
    input.value = 'hidden'
    input.removeAttribute('value')
  })
  await shot('copy', button('Copy'), button('Done'))
  await button('Done').click()
  await figure(restricted, 'sharing/sign-in', [
    restricted.getByRole('heading', { name: 'Open a shared page' }),
    restricted.getByLabel('Username'),
  ])
  await login(restricted)
  await ready(restricted)
  await restricted.goto('/shared')
  await restricted.getByText('No shared folders or pages').waitFor()
  await restricted.close()

  await audience.selectOption('public')
  await dialog.getByRole('combobox', { name: 'Version', exact: true }).selectOption('1')
  await dialog.getByText(/Anyone with a copy/).waitFor()
  const live = dialog.locator('.row').filter({ hasText: 'Restricted · Live' }).last()
  await live.waitFor()
  await shot('public', dialog.locator('p.notice'), content.locator('..').locator('..'), expires)
  await button('Review link').click()
  await dialog.getByRole('heading', { name: 'Review link' }).waitFor()
  await shot('public-review', dialog.locator('p.notice'), dialog.getByText(/Snapshot · v1/), button('Create link'))
  await button('Create link').click()
  const guest = await newReader()
  await useLink(guest)
  await ready(guest)
  const frame = guest.frameLocator('iframe')
  await frame.getByLabel('Photos').fill('6')
  await button('Calculate', frame).click()
  await frame.getByText('90 seconds', { exact: true }).waitFor()
  assert.equal(await guest.getByRole('complementary').count(), 0)
  await figure(guest, 'sharing/reader', [frame.getByRole('heading'), frame.locator('form')])
  await guest.close()
  await button('Done').click()
  const snapshot = dialog.locator('.row').filter({ hasText: 'Anyone · Snapshot v1' }).last()
  await snapshot.waitFor()
  await shot('existing', snapshot, live)
  await revoke(snapshot)
  await revoke(live)
  await page.locator('.toast').waitFor({ state: 'hidden' })
  await shot('revoked', snapshot, live)
  if (!settings.public_links) await publicSetting(false)

  // Isolate the folder grant and disabled group from all other walkthroughs.
  const former = await api('/admin/groups', { display_name: 'Former observers', member_ids: [] })
  const observations = await agent('/folders', { project_id: project, title: 'Observation diary' })
  const targets = await createActive({
    project_id: project,
    parent_id: observations.id,
    title: 'Tonight’s targets',
    files: [{ path: 'index.html', text: '<main>Tonight’s targets</main>' }],
  })
  const grant = async (id, principal_id) => {
    const path = '/items/' + id + '/grants'
    const { access_version } = await api(path)
    await api(path, { access_version, grants: [{ principal_id, role: 'viewer' }] }, 'PUT')
  }
  await grant(observations.id, sky.id)
  await grant(targets.page_id, former.id)
  await api('/admin/groups/' + former.id, { version: former.version, disabled: true }, 'PATCH')
  await page.goto('/p/' + targets.page_id)
  await button('Share').click()
  await dialog.getByText('Disabled', { exact: true }).waitFor()
  await shot(
    'inherited',
    dialog.locator('.role-row'),
    dialog.getByText('Folder · Observation diary').locator('../..'),
  )
}
