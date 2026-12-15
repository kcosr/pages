// Independent reader walkthrough. Start only through tests/live.rs. The
// browser has no API client, seeded pages, storage state or page identifiers.
import { chromium, expect } from '@playwright/test'
import { randomUUID } from 'node:crypto'
import assert from 'node:assert/strict'

const {
  PAGES_UI_SCENARIO: profile,
  PAGES_GUIDE_ORIGIN: origin,
  PAGES_FIXTURE_LOGIN: login,
  PAGES_FIXTURE_PASSWORD: password,
} = process.env
assert(profile === 'reader' && login && password && new URL(origin).hostname === 'localhost')

const title = 'Dark-sky checklist'
const folder = 'Field guides'
const ravi = 'Ravi Shah'
const raviPassword = randomUUID()
const first = 'Spare batteries'
const update = 'Spare batteries and a charger'
const phone = { width: 390, height: 844 }
const browser = await chromium.launch()
const errors = []
let phase
function step(name) {
  phase = name
  console.log('Guide reader · ' + name)
}
async function session(viewport = { width: 1250, height: 850 }) {
  const page = await browser.newPage({ viewport, hasTouch: true })
  page.setDefaultTimeout(7500)
  page.on('pageerror', (e) => errors.push(e.name))
  return page
}
const main = (page) => page.getByRole('main')
const dialog = (page) => page.getByRole('dialog')
const library = (page) => page.getByRole('complementary')
const button = (panel, name) => panel.getByRole('button', { name, exact: typeof name === 'string' })
const click = (panel, name) => button(panel, name).click()
const label = (panel, name) => panel.getByLabel(name, { exact: true })
const visible = (panel, text) => expect(panel.getByText(text, { exact: true })).toBeVisible()
const frame = (page) => page.frameLocator('iframe')
const contents = (page) => main(page).getByRole('textbox', { name: /contents/i })
async function signIn(page, user, secret) {
  await label(page, 'Username').fill(user)
  await label(page, 'Password').fill(secret)
  await click(page, 'Sign in')
}

async function guideExample(page) {
  // start.md and editing.md. Take the actual example from the bundled guide.
  await click(page, 'Management menu')
  const opened = page.context().waitForEvent('page')
  await dialog(page).getByRole('link', { name: 'Help' }).click()
  const guide = await opened
  guide.setDefaultTimeout(7500)
  await guide.getByRole('link', { name: 'Edit a page and save a draft' }).click()
  const html = await guide.locator('pre').filter({ hasText: title }).innerText()
  await guide.close()
  await page.keyboard.press('Escape')
  assert(html.includes(first))
  // The guide tells readers without sky.svg to omit the image line.
  return html
    .split('\n')
    .filter((line) => !line.includes('<img '))
    .join('\n')
}

async function account(page) {
  // teams.md
  await click(page, 'Management menu')
  await click(dialog(page), 'Settings')
  await click(page, 'Users')
  await click(page, 'New local user')
  const form = dialog(page)
  await label(form, 'Display name').fill(ravi)
  await label(form, 'Username').fill('ravi')
  await form.getByLabel(/^Password/).fill(raviPassword)
  await expect(label(form, 'Site administrator')).not.toBeChecked()
  await click(form, 'Create user')
  await visible(main(page), ravi)
  await click(page, 'Management menu')
  await click(dialog(page), 'My pages')
}

async function checkPage(page, expected) {
  await expect(frame(page).getByRole('heading', { name: title })).toBeVisible()
  await expect(frame(page).getByRole('checkbox', { name: expected, exact: true })).toBeVisible()
}

async function history(page, version) {
  await click(page, 'Revision history')
  await visible(dialog(page), 'v' + version)
  await visible(dialog(page), 'Current')
  if (version === 2) await visible(dialog(page), 'v1')
  await page.keyboard.press('Escape')
}

async function publish(page, version) {
  // editing.md and review.md
  const expected = version === 1 ? first : update
  await label(page, 'Change summary').fill(version === 1 ? 'First checklist' : 'Pack a charger too')
  await click(page, 'Save draft')
  await expect(main(page).getByRole('status').filter({ hasText: 'Private draft saved' })).toBeVisible()
  await click(library(page), 'Drafts')
  await click(main(page), 'My working drafts')
  await click(main(page), /Continue draft/)
  await expect(contents(page)).toHaveValue(new RegExp(expected))
  await click(page, 'Request review')
  await click(dialog(page), 'Submit for review')
  await visible(main(page), 'pending')
  await click(library(page), 'Drafts')
  await click(main(page), 'Pending review')
  await click(main(page), /Dark-sky checklist/)
  await visible(main(page), 'Changes')
  await main(page).locator('summary').filter({ hasText: 'index.html' }).click()
  await expect(main(page).locator('pre')).toContainText(expected)
  await click(page, 'Preview')
  await checkPage(page, expected)
  await frame(page).getByRole('checkbox', { name: 'Red headlamp' }).check()
  await click(dialog(page), 'Close dialog')
  await visible(main(page), 'Who will see it')
  await click(main(page), 'Publish')
  await expect(dialog(page)).toContainText('v' + version + ' of ' + title)
  await click(dialog(page), 'Publish revision')
  await checkPage(page, expected)
  await history(page, version)
}

async function find(page) {
  // search.md
  await expect(main(page).getByRole('heading', { name: folder })).toBeVisible()
  await click(page, 'Search')
  const query = label(main(page), 'Search the library')
  await query.fill('Dark-sky')
  await label(main(page), 'Search in').selectOption({ label: 'This folder and subfolders' })
  await label(main(page), 'Type').selectOption({ label: 'Pages' })
  const match = button(main(page), /^Dark-sky checklist/)
  await expect(match).toContainText(folder)
  await query.press('ArrowDown')
  await expect(match).toBeFocused()
  await page.keyboard.press('Enter')
  await checkPage(page, first)
}

async function privateSearch(page) {
  await click(page, 'Search')
  await label(main(page), 'Search the library').fill(title)
  await visible(main(page), 'No matches')
  await expect(main(page).getByText(folder)).toHaveCount(0)
}

async function addRecipient(form) {
  await label(form, 'Add a person or group').fill('Ravi')
  await click(form, /Ravi Shah/)
}

async function share(page, recipient) {
  // sharing.md. Verify library visibility and link-only access independently.
  const form = dialog(page)
  step('grant Viewer and inspect Shared with me on a phone')
  await click(page, 'Share')
  await click(form, 'Library access')
  await addRecipient(form)
  await form.getByRole('combobox').selectOption({ label: 'Viewer' })
  await click(form, 'Save access')
  await visible(page, 'Access updated')
  await button(recipient, 'Library').tap()
  await button(library(recipient), 'Shared with me').tap()
  await button(main(recipient), /^Dark-sky checklist/).tap()
  await checkPage(recipient, update)
  await expect(recipient.getByText(folder)).toHaveCount(0)
  await expect(button(recipient, 'Revision history')).toHaveCount(0)
  await button(recipient, 'Page actions').tap()
  await expect(button(dialog(recipient), 'Edit source')).toHaveCount(0)
  await button(dialog(recipient), 'Why can I see this?').tap()
  await expect(dialog(recipient)).toContainText(/viewer/i)
  await recipient.keyboard.press('Escape')

  step('remove the direct grant and check library visibility')
  await click(page, 'Share')
  await click(form, /Remove.*Ravi/)
  await click(form, 'Save access')
  await expect(form).toHaveCount(0)
  await recipient.goto(origin)
  await privateSearch(recipient)

  step('review and create a restricted link')
  await click(page, 'Share')
  await click(form, 'Links')
  // Public links are off in a new installation. Check the already selected audience.
  const audience = form.getByRole('combobox', { name: 'Who can use the link' })
  await expect(audience.locator('option:checked')).toHaveText('Restricted link')
  await addRecipient(form)
  await form.getByRole('combobox', { name: /Content/ }).selectOption({ label: 'Live · latest published' })
  await label(form, 'No expiry').check()
  await click(form, 'Review link')
  await expect(form).toContainText(ravi)
  await expect(form).toContainText('1 eligible now')
  await expect(form).toContainText('No expiry')
  await click(form, 'Create link')
  await visible(form, 'Link created')
  // Read the one-time field without placing a credential on the OS clipboard.
  const address = await form.getByRole('textbox').inputValue()
  assert(address.startsWith(origin + '/s#'))
  await click(form, 'Done')
  const reader = await session(phone)
  await reader.goto(address)
  await signIn(reader, 'ravi', raviPassword)
  await checkPage(reader, update)
  await expect(button(reader, 'Library')).toHaveCount(0)
  await expect(button(reader, 'Page actions')).toHaveCount(0)
  await recipient.goto(origin)
  await privateSearch(recipient)

  step('revoke the restricted link and retry its original address')
  page.once('dialog', (d) => d.accept())
  await click(form, 'Revoke')
  await visible(form, 'Revoked')
  await page.keyboard.press('Escape')
  await reader.close()
  await denied(recipient, address)
  return address
}

async function denied(page, address) {
  await page.goto(origin)
  await page.goto(address)
  await expect(page.getByRole('alert')).toBeVisible()
  await expect(page.locator('iframe')).toHaveCount(0)
}

async function recover(page) {
  // recovery.md and library.md
  step('move the published page to Trash after reviewing its revisions')
  await click(page.getByRole('navigation'), folder)
  await click(main(page), /Actions for Dark-sky checklist/)
  const form = dialog(page)
  await click(form, 'Move to Trash')
  await click(form, 'Review changes')
  await expect(form).toContainText('2 revisions')
  await form.getByText(/View affected items/).click()
  await expect(form).toContainText(title)
  await click(form, 'Move to Trash')
  await expect(form).toHaveCount(0)
  await privateSearch(page)

  step('restore from Trash at phone width, then check both revisions')
  await page.setViewportSize(phone)
  await button(page, 'Library').tap()
  await button(library(page), 'Trash').tap()
  await label(main(page), 'Trash in').selectOption({ label: 'My pages' })
  await expect(main(page)).toContainText(title)
  await expect(main(page)).toContainText('1 item')
  await button(main(page), 'Restore').tap()
  await expect(label(form, 'Name after restore')).toHaveValue(title)
  await button(form, 'Review changes').tap()
  await expect(form).toContainText(folder)
  await button(form, 'Restore').tap()
  await visible(page, 'Restored')
  await button(page, 'Library').tap()
  await button(library(page), folder).tap()
  await button(main(page), title).tap()
  await checkPage(page, update)
  await history(page, 2)
  await frame(page).getByRole('checkbox', { name: 'Warm layers' }).check()
  await button(page, 'Focus mode').tap()
  await button(page, 'Show navigation').tap()
  await expect(frame(page).getByRole('checkbox', { name: 'Warm layers' })).toBeChecked()
  await button(page, 'Page actions').tap()
  await button(form, 'Share').tap()
  await button(form, 'Links').tap()
  await visible(form, 'Revoked')
}

try {
  step('sign in, open Help and read the checklist example')
  const owner = await session()
  await owner.goto(origin)
  await signIn(owner, login, password)
  const sample = await guideExample(owner)
  step('create a non-administrator account for a second reader')
  await account(owner)
  const recipient = await session(phone)
  await recipient.goto(origin)
  await signIn(recipient, 'ravi', raviPassword)
  await visible(main(recipient), 'My pages')

  step('publish the checklist in Field guides and verify v1')
  await click(main(owner), 'New folder')
  await label(dialog(owner), 'Name').fill(folder)
  await click(dialog(owner), 'Create folder')
  await click(main(owner), folder)
  await click(main(owner), 'New page')
  await label(owner, 'Page title').fill(title)
  await contents(owner).fill(sample)
  await publish(owner, 1)
  const stableAddress = owner.url()
  await privateSearch(recipient)

  step('find the checklist in its folder and review an update')
  await click(owner.getByRole('navigation'), folder)
  await find(owner)
  await click(owner, 'Page actions')
  await click(dialog(owner), 'Edit source')
  await expect(contents(owner)).toHaveValue(new RegExp(first))
  await contents(owner).fill(sample.replace(first, update))
  await publish(owner, 2)
  assert(owner.url() === stableAddress)
  const address = await share(owner, recipient)
  await recover(owner)
  assert(owner.url() === stableAddress)
  await denied(recipient, address)
  assert.deepEqual(errors, [])
  step('complete')
} catch (e) {
  // Never emit raw traces, passwords, reader links or preview tickets.
  const at = String(e.stack)
    .split('\n')
    .filter((line) => line.includes('reader.mjs:'))
  console.error('Guide reader failed during', phase, e.name, at)
  process.exitCode = 1
} finally {
  await browser.close()
}
