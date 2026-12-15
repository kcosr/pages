// Launched by tests/microsoft/acceptance.rs with its ephemeral PostgreSQL,
// signed identity provider, Graph peer and real embedded Pages application.
import { strict as assert } from 'node:assert'
import { figureSession } from './capture.mjs'
import { requireWeb } from './figures.mjs'

const { chromium, expect } = requireWeb('@playwright/test')
const {
  PAGES_GUIDE_ORIGIN: origin,
  PAGES_FIXTURE_PASSWORD: password,
  PAGES_FIXTURE_TENANT: tenant,
  PAGES_FIXTURE_CLIENT: client,
  PAGES_FIXTURE_GROUP: group,
} = process.env
assert(
  /^http:\/\/localhost:\d+$/.test(origin) && password && tenant && client && group,
  'Use the private Microsoft fixture',
)
const { figure, finish } = figureSession('microsoft', {
  sensitive: [password, origin],
  write: process.env.PAGES_CAPTURE === '1',
})
const browser = await chromium.launch({
  args: ['--no-sandbox', '--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE localhost'],
})
const visit = async (width, height) => {
  const page = await browser.newPage({
    baseURL: origin,
    viewport: { width, height },
    locale: 'en-US',
    timezoneId: 'UTC',
    reducedMotion: 'reduce',
  })
  page.setDefaultTimeout(9000)
  await page.route('**/*', (route) =>
    new URL(route.request().url()).origin === origin ? route.continue() : route.abort(),
  )
  await page.goto('/')
  return page
}
const button = (page, name) => page.getByRole('button', { name, exact: true })
const link = (page, name) => page.getByRole('link', { name, exact: true })
const hideCallback = async (page) => {
  // The fixture's ephemeral port changes on every run.
  await page.getByText(/^Web callback/).evaluate((line) => {
    line.style.visibility = 'hidden'
  })
}
try {
  const admin = await visit(1000, 1020)
  const field = (label) => admin.getByLabel(label)
  const click = (name) => button(admin, name).click()
  const save = async (source) => {
    await click('Save Microsoft settings')
    await admin.getByText('Source · ' + source, { exact: true }).waitFor()
    await admin.getByText('Microsoft settings updated').click()
  }
  await field('Username').fill('ada')
  await field('Password').fill(password)
  await click('Sign in')
  await click('Management menu')
  await click('Settings')
  await click('Microsoft Entra')
  await field('Microsoft sign-in').check()
  await field('Tenant ID').fill(tenant)
  await field('Application client ID').fill(client)
  await hideCallback(admin)
  await figure(admin, 'microsoft/sign-in-groups', [
    field('Microsoft sign-in').locator('..'),
    field('Tenant ID'),
    field('Application client ID'),
    field('Membership lifetime'),
  ])
  await click('Add mapping')
  await field('Group name').fill('Observatory team')
  await field('Group object ID').fill(group)
  await field('Allow sign-in').check()
  await click('Test setup')
  await admin.getByText(/Setup check passed/).waitFor()
  await save('claims')

  const member = await visit(870, 685)
  const signIn = link(member, 'Sign in with Microsoft')
  await signIn.waitFor()
  await figure(member, 'microsoft/sign-in', [signIn])
  await signIn.click()
  await button(member, 'Management menu').click()
  await button(member, 'Account and tokens').click()
  const checked = member.getByText(/^Membership source · claims/)
  const renew = link(member, 'Sign in with Microsoft again')
  await checked.waitFor()
  await member.getByRole('heading', { name: 'Mira Chen' }).waitFor()
  await member.mouse.move(8, 8)
  await figure(member, 'microsoft/renew', [checked, renew])
  const renewed = member.waitForResponse(
    (r) => r.url().startsWith(origin + '/auth/microsoft/callback?') && r.status() === 303,
  )
  await renew.click()
  await renewed
  await checked.waitFor()
  assert.equal(new URL(member.url()).pathname, '/account')
  await member.close()

  const user = admin
    .locator('section.block')
    .filter({ has: admin.locator('strong').filter({ hasText: 'Mira Chen' }) })
    .last()
  const observed = user.getByText(/^Observed /)
  const schedule = user.getByText(/^Last checked /)
  const refresh = button(user, 'Refresh now')
  const status = async (label) => {
    await admin.reload()
    await hideCallback(admin)
    await user.getByText('Mira Chen · ' + label, { exact: true }).waitFor()
    await user.evaluate((el) => el.scrollIntoView({ block: 'end' }))
    await admin.mouse.move(8, 8)
  }
  await admin.setViewportSize({ width: 1010, height: 575 })
  await status('Current')
  await expect(user.getByText(/Source · claims/)).toBeVisible()
  await figure(admin, 'microsoft/claims-user', [
    field('User object ID'),
    button(admin, 'Invite user'),
    user.getByText(/^Admission /),
    observed,
  ])
  await field('Use Microsoft Graph').check()
  await admin.setViewportSize({ width: 1000, height: 842 })
  await field('Use Microsoft Graph').evaluate((el) => el.closest('label').scrollIntoView({ block: 'start' }))
  await figure(admin, 'microsoft/graph-groups', [
    field('Refresh interval'),
    field('Group object ID'),
    field('Allow sign-in').locator('../..'),
    button(admin, 'Test setup'),
  ])
  await click('Test setup')
  await admin.getByText(/Setup check passed/).waitFor()
  admin.once('dialog', (d) => d.accept())
  await save('graph')
  const readUser = async () => {
    const response = await admin.request.get('/api/v1/admin/directory')
    assert(response.ok())
    return (await response.json()).users[0]
  }
  await expect.poll(async () => (await readUser())?.source, { timeout: 15000 }).toEqual('graph')
  await admin.setViewportSize({ width: 1010, height: 606 })
  await status('Current')
  const prior = await readUser()
  assert(prior.observed_at && prior.last_attempt_at && prior.next_refresh_at)
  await figure(admin, 'microsoft/sync', [user.getByText('Mira Chen · Current'), observed, schedule, refresh])
  // The next real worker request receives a 429 from the local Graph peer.
  await refresh.click()
  await expect
    .poll(async () => (await readUser())?.last_error_code, { timeout: 15000 })
    .toEqual('directory_throttled')
  const failed = await readUser()
  assert.equal(failed.observed_at, prior.observed_at)
  assert.notEqual(failed.last_attempt_at, prior.last_attempt_at)
  await status('Needs refresh')
  await figure(admin, 'microsoft/failure', [
    user.getByText('Mira Chen · Needs refresh'),
    schedule,
    user.getByText('directory_throttled'),
  ])
  finish()
} finally {
  await browser.close()
}
