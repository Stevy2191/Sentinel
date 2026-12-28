import { expect, test } from './test'

test('a printer tells what is left of its supplies', async ({ page }) => {
  await page.goto('/hosts?q=print-hq-01')
  await page.getByRole('link', { name: 'print-hq-01' }).click()
  const supplies = page.getByRole('region', { name: 'Supplies' })
  await expect(supplies.getByRole('term').first()).toHaveText('Magenta toner')
  await expect(supplies.getByRole('definition').filter({ hasText: '8%' }).first()).toBeVisible()
  await expect(supplies.getByText('Some left')).toBeVisible()
  await expect(page.getByText('48,213', { exact: true })).toBeVisible()
})
