import { strict as assert } from 'node:assert'

export async function capture({ page, figure, api, createActive, project, folder, origin }) {
  const main = page.getByRole('main')
  const dialog = page.getByRole('dialog')
  const button = (name, scope = page) => scope.getByRole('button', { name, exact: true })
  const submit = (name) => button(name, dialog).click()
  const review = () => submit('Review changes')
  const confirm = async (name) => {
    await submit(name)
    await dialog.waitFor({ state: 'hidden' })
    await page.locator('.toast').click()
  }
  const actions = (name) => button('Actions for ' + name, main).click()
  const desktop = () => page.setViewportSize({ width: 1080, height: 740 })
  const shot = async (name, ...targets) => {
    await page.mouse.move(10, 20)
    await figure(page, 'recovery/' + name, targets)
  }
  const user = (display_name, local_login, password = crypto.randomUUID()) =>
    api('/admin/users', { display_name, local_login, password, administrator: false })
  const mira = await user('Mira Quinn', 'mquinn')
  const password = crypto.randomUUID()
  const ellis = await user('Ellis Park', 'epark', password)
  const owner = (await api('/session')).user_id
  const team = await api('/projects', { name: 'Lunar Survey', owner_id: owner })
  const grant = async (path, id, role) => {
    const { access_version, grants } = await api(path)
    const keep = grants.map(({ principal_id, role }) => ({ principal_id, role }))
    await api(path, { access_version, grants: [...keep, { principal_id: id, role }] }, 'PUT')
  }
  await grant('/projects/' + team.id + '/members', mira.id, 'editor')
  const source = { title: 'Observation notes', project_id: project, parent_id: folder }
  const notes = await api('/folders', source)
  const pages = []
  for (const title of ['Moonrise', 'Lunar eclipse']) {
    const { page_id, active_version } = await createActive({
      title,
      project_id: project,
      parent_id: notes.id,
      files: [{ path: 'index.html', text: '<!doctype html><title>' + title + '</title><h1>' + title + '</h1>' }],
    })
    assert.equal(active_version, 1)
    pages.push(page_id)
  }
  const links = (id) => '/pages/' + id + '/links'
  const share = async () => {
    for (const id of pages) {
      const { access_version } = await api(links(id))
      const request = {
        access_version,
        recipient_ids: [ellis.id],
        restricted: true,
        snapshot_no: null,
        expires_at: null,
      }
      const { confirmation } = await api('/pages/' + id + '/link-preview', request)
      await api(links(id), { ...request, confirmation })
    }
  }
  for (const id of pages) await grant('/items/' + id + '/grants', ellis.id, 'viewer')
  await share()

  // 1. Inspect the entire batch and confirm moving the folder to Trash.
  await desktop()
  await page.goto('/folders/' + folder)
  await actions(source.title)
  await submit('Move to Trash')
  await review()
  await dialog.getByText('View affected items').click()
  await shot(
    'trash',
    dialog.getByText(/direct grants/),
    dialog.locator('details'),
    button('Move to Trash', dialog),
  )
  await confirm('Move to Trash')

  // 2. Reuse the old name and reproduce a real conflict when restoring.
  await api('/folders', source)
  await page.setViewportSize({ width: 430, height: 675 })
  await page.goto('/trash')
  const trashIn = page.getByLabel('Trash in')
  await trashIn.selectOption(project)
  const restore = button('Restore', main.locator('.library-row').filter({ hasText: source.title }))
  await shot('find', trashIn, restore)
  await desktop()
  await restore.click()
  await review()
  await dialog.getByText('Choose a different name in this folder.').waitFor()
  await dialog
    .getByRole('alert')
    .locator('small')
    .evaluate((line) => {
      line.style.visibility = 'hidden'
    })
  const name = dialog.getByLabel('Name after restore')
  const recovered = 'Recovered observations'
  await name.fill(recovered)
  await shot('rename', name, button('Use project root', dialog), button('Review changes', dialog))
  await review()
  await confirm('Restore')
  await page.goto('/folders/' + folder)
  await shot('restored', button(source.title, main), button(recovered, main))
  for (const id of pages) {
    const { items } = await api(links(id))
    assert.equal(items.length, 1)
    assert(items[0].revoked_at)
  }

  // 3. Transfer only this example, with two direct grants and two fresh links.
  await share()
  const override = '/items/' + notes.id + '/activation-policy'
  const original = await api(override)
  await api(override, { access_version: original.access_version, policy: 'allow' }, 'PUT')
  await actions(recovered)
  await submit('Move to folder')
  const destination = dialog.getByLabel('Destination project')
  await destination.selectOption(team.id)
  await dialog.getByText('No subfolders here').waitFor()
  await shot('destination', destination, button('Review changes', dialog))
  await review()
  await dialog.getByText(/This move clears 1 activation policy/).waitFor()
  await shot(
    'transfer',
    dialog.locator('p.notice.error'),
    dialog.getByText(/Configured agent activation/),
    dialog.locator('.columns'),
    button('Move', dialog),
  )
  await confirm('Move')
  const reset = await api(override)
  assert.equal(reset.policy, 'inherit')
  assert.equal(reset.effective, 'human')
  await page.goto('/folders/' + notes.id)
  await shot('transferred', page.getByRole('navigation').getByText(team.name), button('Moonrise', main))
  for (const id of pages) {
    assert.equal((await api('/items/' + id + '/grants')).grants.length, 0)
    assert((await api(links(id))).items.every((link) => link.revoked_at))
  }

  // 4. Empty only our disposable project. Leave the site policy as we found it.
  const policy = async (enabled) => {
    const { access_version, public_links, allow_api_tokens, index_text, allow_empty_trash } =
      await api('/admin/settings')
    if (enabled !== allow_empty_trash)
      await api(
        '/admin/settings',
        { access_version, public_links, allow_api_tokens, index_text, allow_empty_trash: enabled },
        'PUT',
      )
    return allow_empty_trash
  }
  const initial = await policy(true)
  try {
    await page.goto('/projects/' + team.id)
    await actions(recovered)
    await submit('Move to Trash')
    await review()
    await confirm('Move to Trash')
    await page.goto('/trash')
    await trashIn.selectOption(team.id)
    await main.locator('.library-row').filter({ hasText: recovered }).waitFor()
    await button('Empty Trash', main).click()
    await review()
    const typed = dialog.getByLabel('Type ' + team.name + ' to confirm')
    await typed.fill(team.name)
    await shot(
      'empty',
      typed,
      dialog.locator('details[open]').filter({ hasText: recovered }),
      button('Empty Trash', dialog),
    )
    await confirm('Empty Trash')
    await shot('emptied', trashIn, main.getByText('Trash is empty'))
  } finally {
    await policy(initial)
  }

  // 5. An independent operator decides on the recovery request.
  // Seed the departing user's real private library under their own login.
  // The requesting administrator has no access to these pages.
  const observer = await page.context().browser().newContext({ baseURL: origin })
  try {
    const post = async (path, data, extra = {}) => {
      const res = await observer.request.post('/api/v1' + path, { headers: { Origin: origin, ...extra }, data })
      assert.equal(res.status(), 200, 'Observer fixture ' + path)
      return res.json()
    }
    const { csrf_token, project_id } = await post('/session', { login: 'epark', password })
    const { secret } = await post(
      '/account/tokens',
      {
        operation_id: crypto.randomUUID(),
        label: 'Field records',
        project_ids: [project_id],
        expires_days: 1,
        scopes: ['browse', 'organize', 'submit'],
      },
      { 'X-CSRF-Token': csrf_token },
    )
    const submitVersion = async (path, input) => {
      const response = await fetch(origin + '/api/v1' + path, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json', Authorization: 'Bearer ' + secret, Origin: origin },
        body: JSON.stringify({ operation_id: crypto.randomUUID(), project_id, ...input }),
      })
      assert.equal(response.status, 200)
      return response.json()
    }
    for (const title of ['May observations', 'June observations']) {
      const folder = await submitVersion('/folders', { title })
      const record = await submitVersion('/pages', {
        title: 'Field notes',
        parent_id: folder.id,
        files: [{ path: 'index.html', text: '<!doctype html><h1>' + title + '</h1>' }],
      })
      assert.equal(record.status, 'saved')
      assert.equal(record.active_version, null)
      const active = await post(
        '/pages/' + record.page_id + '/activations',
        {
          operation_id: crypto.randomUUID(),
          version_no: record.version_no,
          expected_activation: record.activation_no,
        },
        { 'X-CSRF-Token': csrf_token },
      )
      assert.equal(active.active_version, 1)
    }
  } finally {
    await observer.close()
  }
  // A shared project becomes eligible only when no Owner can still manage it.
  const lee = await user('Lee Chen', 'lchen')
  const archive = await api('/projects', { name: 'Sky archive', owner_id: owner })
  const members = '/projects/' + archive.id + '/members'
  const { access_version } = await api(members)
  const change = {
    access_version,
    grants: [ellis, lee].map(({ id }) => ({ principal_id: id, role: 'owner' })),
  }
  const impact = await api(members + '-preview', change)
  assert.equal(impact.remaining_role, null)
  assert.equal(impact.owners_after.length, 2)
  await api(members, { ...change, confirmation: impact.confirmation }, 'PUT')
  await api('/admin/users/' + ellis.id, { version: ellis.version, disabled: true }, 'PATCH')
  const recoveries = async () => (await api('/admin/recoveries')).items.find((i) => i.project_id === archive.id)
  assert.equal(await recoveries(), undefined)
  await api('/admin/users/' + lee.id, { version: lee.version, disabled: true }, 'PATCH')
  const waiting = await recoveries()
  assert.deepEqual(waiting.owners.map(({ id }) => id).sort(), [ellis.id, lee.id].sort())
  assert(waiting.owners.every(({ disabled }) => disabled))
  await page.goto('/admin/recovery')
  const row = main.locator('.row').filter({ hasText: 'Ellis Park' }).filter({ hasText: 'Personal' })
  const request = button('Request recovery', row)
  const shared = main.locator('.row').filter({ hasText: 'Sky archive' })
  for (const person of waiting.owners) {
    await shared.getByText(person.display_name + ' · ' + person.id.slice(0, 8), { exact: true }).waitFor()
  }
  await figure(page, 'recovery/recovery', [button('Recovery'), row], ['top'])
  const assign = async (reason) => {
    await dialog.getByLabel('Proposed new owner').fill('Mira Quinn')
    await dialog.getByRole('button', { name: /Mira Quinn/ }).click()
    await dialog.getByLabel('Reason').fill(reason)
  }
  await button('Request recovery', shared).click()
  const transfer = dialog.getByText(/Transfer ownership/)
  for (const person of waiting.owners) {
    assert((await transfer.innerText()).includes(person.display_name + ' (' + person.id.slice(0, 8) + ')'))
  }
  await assign('The new team lead needs to manage the shared archive.')
  await shot('reassign', transfer, dialog.getByLabel('Reason'), button('Request recovery', dialog))
  await page.keyboard.press('Escape')
  await dialog.waitFor({ state: 'hidden' })
  await request.click()
  await assign('The archive team needs the retired observer’s field records.')
  const auth = dialog.getByLabel('Organizational authorization')
  await auth.fill('Records committee approval 42')
  await shot('convert', dialog.getByText('Mira Quinn', { exact: true }), auth, button('Request recovery', dialog))
  await submit('Request recovery')
  await dialog.getByText('Awaiting an independent operator decision.').waitFor()
  assert.match(await dialog.locator('code').innerText(), /^[a-f0-9-]{36}$/)
  await dialog.locator('code').evaluate((field) => {
    field.textContent = '00000000-0000-0000-0000-000000000000'
  })
  await shot(
    'pending',
    dialog.locator('code'),
    dialog.getByText(/^Expires /),
    dialog.getByText(/^The request covers 2 pages, 2 folders and 2 activated versions/),
    dialog.getByText(/^Conversion clears grants/),
  )
}
