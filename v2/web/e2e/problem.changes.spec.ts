import { expect, test } from './test'

test('works on a problem from its own page', async ({ page }) => {
  await page.goto('/problems?q=sql-01')
  await page.getByRole('table', { name: 'Problems' }).locator('tbody tr').getByRole('link').last().click()
  await expect(page).toHaveURL(/\/problems\/\d+$/)
  await page.getByRole('button', { name: 'Acknowledge' }).click()
  const ack = page.getByRole('dialog')
  await ack.getByLabel('Note').fill('Looking at the logs.')
  await ack.getByRole('button', { name: 'Acknowledge' }).click()
  await expect(ack).toBeHidden()
  const timeline = page.getByRole('group', { name: 'Timeline' })
  await expect(timeline.getByText('Acknowledged by alex')).toBeVisible()
  await expect(page.getByRole('button', { name: 'Take back acknowledgement' })).toBeVisible()

  await page.getByRole('button', { name: 'Comment' }).click()
  await expect(page.getByLabel('Comment', { exact: true })).toBeFocused()
  await page.keyboard.type('Old backups <b>removed</b>.')
  await page.getByRole('button', { name: 'Post' }).click()
  await expect(timeline.getByText('Old backups <b>removed</b>.')).toBeVisible()
  await expect(page.getByLabel('Comment', { exact: true })).toHaveValue('')
})
