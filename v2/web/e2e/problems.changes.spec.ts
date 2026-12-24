import type { Page } from '@playwright/test'
import { expect, test } from './test'

const rows = (page: Page) => page.getByRole('table', { name: 'Problems' }).locator('tbody tr')

test('acknowledges several problems, changes one and suppresses it', async ({ page }) => {
  await page.goto('/problems?q=annex-dist-01')
  await expect(rows(page)).toHaveCount(1)
  await expect(rows(page)).toContainText('root cause of 4 more')
  await page.getByLabel('Show symptoms').check()
  await expect(rows(page)).toHaveCount(3)
  await expect(page.getByRole('button', { name: 'Acknowledge selected' })).toBeDisabled()
  await page.getByRole('checkbox', { name: 'Select every row on this page' }).check()
  await page.getByRole('button', { name: 'Acknowledge selected' }).click()
  const ack = page.getByRole('dialog', { name: 'Acknowledge 3 problems' })
  await ack.getByLabel('Note').fill('Fiber crew is on site.')
  await ack.getByRole('button', { name: 'Acknowledge' }).click()
  await expect(ack).toBeHidden()
  await expect(page.getByText('3 problems acknowledged')).toBeVisible()
  await expect(rows(page).filter({ hasText: 'alex' })).toHaveCount(3)

  const ssh = rows(page).filter({ hasText: 'port 22' })
  const more = async (what: string) => {
    await ssh.getByRole('checkbox').check()
    await page.getByRole('button', { name: 'More' }).click()
    await page.getByRole('button', { name: what }).click()
  }
  await more('Change severity…')
  const severity = page.getByRole('dialog', { name: 'Change the severity of the problem' })
  await severity.getByLabel('Severity').selectOption('information')
  await severity.getByLabel('Why').fill('Only used by hand.')
  await severity.getByRole('button', { name: 'Change' }).click()
  await expect(severity).toBeHidden()
  await expect(ssh).toContainText('Information')

  await more('Close…')
  const close = page.getByRole('dialog', { name: 'Close the problem' })
  await close.getByRole('button', { name: 'Close problem' }).click()
  await expect(page.getByText('It closes by itself when the check is OK again')).toBeVisible()
  await expect(close).toBeHidden()

  await more('Suppress…')
  const quiet = page.getByRole('dialog', { name: 'Suppress the problem' })
  await quiet.getByLabel('For how long').selectOption({ label: '1 hour' })
  await quiet.getByRole('button', { name: 'Suppress' }).click()
  await expect(quiet).toBeHidden()
  await expect(ssh).toHaveCount(0)
  await page.getByLabel('Show suppressed').check()
  await expect(ssh).toContainText('Suppressed until')
})
