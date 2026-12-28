import { expect, test } from './test'

test('a backup is made, downloaded and could be restored', async ({ page }) => {
  await page.goto('/admin/backups')
  await expect(page.getByText('No backups yet.')).toBeVisible()
  await page.getByRole('button', { name: 'I saved it' }).click()
  await expect(page.getByText('Save the backup key.')).toHaveCount(0)

  await page.getByRole('button', { name: 'Back up now' }).click()
  const table = page.getByRole('table', { name: 'Backups' })
  await expect(table.getByRole('cell', { name: 'By hand' })).toBeVisible({ timeout: 15_000 })
  await expect(page.getByText(/^✓ OK/)).toBeVisible()

  await table.getByRole('button', { name: /^Restore/ }).click()
  const dialog = page.getByRole('dialog')
  await expect(dialog).toContainText('Everybody has to sign in again')
  await dialog.getByRole('button', { name: 'Cancel' }).click()

  await page.getByRole('button', { name: 'Upload backup to restore' }).click()
  await dialog.getByLabel('Backup file').setInputFiles({ name: 'photos.backup', mimeType: 'application/octet-stream', buffer: Buffer.from('holiday photos') })
  await dialog.getByRole('button', { name: 'Upload' }).click()
  await expect(dialog.getByRole('alert')).toContainText('not a Sentinel backup')
  await dialog.getByRole('button', { name: 'Cancel' }).click()
})

test('the schedule and what a backup holds', async ({ page }) => {
  await page.goto('/admin/backups')
  await expect(page.getByText('Keep 14 daily, 8 weekly, 12 monthly')).toBeVisible()
  await page.getByRole('button', { name: 'Change the schedule' }).click()
  const dialog = page.getByRole('dialog')
  await dialog.getByLabel('At').fill('03:30')
  await dialog.getByLabel('Months').fill('6')
  await dialog.getByRole('button', { name: 'Save' }).click()
  await expect(page.getByText('Nightly 03:30')).toBeVisible()
  await expect(page.getByText('Keep 14 daily, 8 weekly, 6 monthly')).toBeVisible()
})

test('where the copies go', async ({ page }) => {
  await page.goto('/admin/backups')
  await page.getByRole('button', { name: 'Change where the copies go' }).click()
  const dialog = page.getByRole('dialog')
  await dialog.getByLabel('Copy each backup to').selectOption('A Windows share or NAS')
  await dialog.getByLabel('Share and folder').fill('nas')
  await dialog.getByLabel('User name').fill('backup')
  await dialog.getByLabel('Password', { exact: true }).fill('only-for-tests')
  await dialog.getByRole('button', { name: 'Test' }).click()
  await expect(dialog.getByRole('alert')).toContainText('The share is written like')
  await dialog.getByRole('button', { name: 'Save' }).click()
  await expect(dialog.getByText(String.raw`Write it like \\server\share\folder.`)).toBeVisible()
  // Nobody listens on this port.
  await dialog.getByLabel('Share and folder').fill('//127.0.0.1:9/backups')
  await dialog.getByRole('button', { name: 'Test' }).click()
  await expect(dialog.getByRole('alert')).toContainText('127.0.0.1:9')
  await dialog.getByRole('button', { name: 'Cancel' }).click()
  await expect(page.getByText('Copies elsewhere')).toBeVisible()
})
