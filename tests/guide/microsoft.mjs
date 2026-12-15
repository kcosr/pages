// Only edit unsaved settings. The real Microsoft endpoints are never contacted.
export async function capture({ page, figure }) {
  const button = (name) => page.getByRole('button', { name, exact: true })
  const field = (label) => page.getByLabel(label)
  await page.setViewportSize({ width: 1000, height: 1052 })
  await button('Management menu').click()
  await button('Settings').click()
  await button('Microsoft Entra').click()
  await field('Microsoft sign-in').check()
  await field('Tenant ID').fill('11111111-1111-4111-8111-111111111111')
  await field('Application client ID').fill('22222222-2222-4222-8222-222222222222')
  await page.locator('#library').getByText('Field guides', { exact: true }).waitFor()
  // Hide the local fixture's host and random port.
  await page.getByText(/^Web callback/).evaluate(line => { line.style.visibility='hidden' })
  await figure(page, 'microsoft/sign-in-groups', [
    field('Microsoft sign-in').locator('..'),
    field('Tenant ID'),
    field('Application client ID'),
    field('Membership lifetime'),
  ])
  await field('Use Microsoft Graph').check()
  await button('Add mapping').click()
  await field('Group name').fill('Observatory team')
  await field('Group object ID').fill('33333333-3333-4333-8333-333333333333')
  await field('Allow sign-in').check()
  await page.setViewportSize({ width: 1000, height: 875 })
  await button('Save Microsoft settings').scrollIntoViewIfNeeded()
  await figure(page, 'microsoft/graph-groups', [
    field('Refresh interval'),
    field('Group object ID'),
    field('Allow sign-in').locator('../..'),
    button('Test setup'),
  ])
}
