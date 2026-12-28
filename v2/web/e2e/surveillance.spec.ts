import { expect, test } from './test'

test('surveillance shows sites by need, and fills a TV', async ({ page }) => {
  const errors: string[] = []
  page.on('console', (m) => m.type() === 'error' && errors.push(m.text()))
  await page.setViewportSize({ width: 1200, height: 750 })
  await page.goto('/dashboards')
  const sites = page.getByRole('region', { name: 'Sites' }).getByRole('listitem')
  await expect(sites.first()).toContainText(/Annex|Data center/)
  await expect(page.getByRole('region', { name: 'Active problems' })).toContainText('annex-dist-01 is down')
  expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0)

  await page.setViewportSize({ width: 1920, height: 1080 })
  await page.getByRole('button', { name: 'TV mode' }).click()
  await expect(page).toHaveURL(/\/tv$/)
  await expect(page.getByRole('navigation', { name: 'Pages' })).toBeHidden()
  await expect(sites.first()).toBeVisible()
  // Nothing outside the screen.
  expect(await page.evaluate(() => [document.documentElement.scrollWidth - innerWidth, document.documentElement.scrollHeight - innerHeight])).toEqual([0, 0])
  await page.getByRole('button', { name: 'Leave TV mode' }).click()
  await expect(page).toHaveURL(/\/dashboards$/)

  await sites.first().getByRole('link').first().click()
  await expect(page).toHaveURL(/\/hosts\?folder_id=\d+/)
  await expect(page.getByRole('table', { name: 'Hosts' }).getByRole('row').nth(1)).toBeVisible()
  expect(errors).toEqual([])
})
