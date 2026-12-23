import { expect, test } from './test'

test('opens a problem from the list and shows what is known about it', async ({ page }) => {
  const errors: string[] = []
  page.on('console', (m) => m.type() === 'error' && errors.push(m.text()))
  await page.setViewportSize({ width: 1200, height: 750 })
  await page.goto('/problems?q=annex-dist-01')
  await page.getByRole('link', { name: 'Host is down' }).click()
  await expect(page).toHaveURL(/\/problems\/\d+$/)
  await expect(page.getByRole('heading', { level: 1, name: 'annex-dist-01 is down' })).toBeVisible()
  await expect(page.getByText('Problem opened')).toBeVisible()
  const others = page.getByRole('table', { name: 'Other problems' })
  await expect(others.getByRole('row')).toHaveCount(3)
  await expect(others).not.toContainText('Host is down')
  expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0)
  expect(errors).toEqual([])
})

test('says so when there is no such problem', async ({ page }) => {
  await page.goto('/problems/999999')
  await expect(page.getByRole('link', { name: 'All problems' })).toBeVisible()
})
