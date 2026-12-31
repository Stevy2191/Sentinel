import { expect, test } from './test'

test('someone chooses how they are alerted', async ({ page }) => {
  await page.goto('/profile')
  const card = page.getByRole('region', { name: 'How you get alerted' })
  const table = card.getByRole('table', { name: 'Media' })
  await expect(table.getByRole('row', { name: /alex@example.org/ })).toContainText('Warning and up')
  await card.getByRole('button', { name: 'Add media' }).click()
  const add = page.getByRole('dialog', { name: 'Add media' })
  await add.getByLabel('Email address').fill('night@example.org')
  await add.getByLabel('Severities').selectOption('Disaster only')
  await add.getByLabel('When').selectOption('After hours')
  await add.getByRole('button', { name: 'Add', exact: true }).click()
  await expect(add).toBeHidden()
  const row = table.getByRole('row', { name: /night@example.org/ })
  await expect(row).toContainText('Disaster only')
  await expect(row).toContainText('After hours')

  // The demo has no mail server.
  await row.getByRole('button', { name: /^Test/ }).click()
  await expect(page.getByText('Could not send a test')).toBeVisible()

  // The same from the page for everyone.
  await page.getByRole('link', { name: 'Users and media' }).click()
  await page.getByRole('region', { name: 'People' }).getByRole('button', { name: /Alex Morgan/ }).click()
  await page.getByRole('region', { name: 'Alex Morgan' }).getByRole('button', { name: /Edit .* night@example.org/ }).click()
  await page.getByRole('dialog', { name: 'Edit media' }).getByRole('button', { name: 'Remove' }).click()
  await expect(row).toBeHidden()
})

test('the delivery log shows what came of each message', async ({ page }) => {
  await page.goto('/alerting/log')
  const table = page.getByRole('table', { name: 'Messages' })
  await expect(table.getByRole('row', { name: /sam@old.example.org/ }).first()).toContainText('Failed after 4 tries')
  await page.getByRole('combobox', { name: 'Outcome' }).selectOption('Outcome: sent')
  await expect(table.getByRole('row', { name: /sam@old.example.org/ })).toHaveCount(0)
  await expect(table.getByRole('row', { name: /Still open: annex-dist-01 is down/ })).toBeVisible()
  await expect(page.getByRole('link', { name: 'Export CSV' })).toHaveAttribute('href', /state=sent/)
  await table.getByRole('link', { name: 'annex-dist-01 is down' }).first().click()
  await expect(page.getByRole('heading', { name: 'annex-dist-01 is down' })).toBeVisible()
})
