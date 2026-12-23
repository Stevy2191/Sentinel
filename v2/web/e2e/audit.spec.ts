import { expect, test } from './test'

test('the audit log is searched, opened, checked and exported', async ({ page }) => {
  await page.goto('/admin/audit')
  const table = page.getByRole('table', { name: 'Audit log' })
  await expect(table.getByRole('row').nth(1)).toBeVisible()

  await page.getByLabel('About').selectOption({ label: 'About: Hosts and services' })
  await page.getByRole('searchbox', { name: 'Who, what, object, IP' }).fill('core-sw-01')
  await expect(page).toHaveURL(/kind=hosts&q=core-sw-01|q=core-sw-01&kind=hosts/)
  await table.getByRole('row', { name: /Added host core-sw-01/ }).getByRole('button', { name: 'Added host' }).click()
  const dialog = page.getByRole('dialog')
  await expect(dialog.getByRole('table', { name: 'What changed' }).getByRole('row', { name: /^name nothing core-sw-01/ })).toBeVisible()
  await dialog.getByRole('button', { name: 'Close' }).click()

  await page.getByRole('searchbox', { name: 'Who, what, object, IP' }).fill('no such thing')
  await expect(page.getByRole('heading', { name: 'Nothing matches' })).toBeVisible()
  await page.getByRole('button', { name: 'Clear the filters' }).click()
  await expect(table.getByRole('row').nth(1)).toBeVisible()

  // No raw keys, ids or codes in the table.
  await page.getByLabel('About').selectOption({ label: 'About: Folders, rules and tags' })
  await expect(table.getByRole('row', { name: /Added folder setting Time zone on All hosts America\/Chicago/ }).first()).toBeVisible()
  await page.getByLabel('About').selectOption({ label: 'About: everything' })
  await expect(table.getByText(/redacted|_id|\bid:/)).toHaveCount(0)

  await page.getByRole('button', { name: 'Check the log' }).click()
  await expect(dialog.getByText('The log is intact.')).toBeVisible()
  await dialog.getByRole('button', { name: 'Close' }).click()

  const download = page.waitForEvent('download')
  await page.getByRole('link', { name: 'Export CSV' }).click()
  expect((await download).suggestedFilename()).toBe('audit-log.csv')
})
