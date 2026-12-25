import { expect, test } from './test'

test('everything a device tells, and what to watch of it', async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 860 })
  await page.goto('/hosts?q=core-sw-02')
  await page.getByRole('link', { name: 'core-sw-02', exact: true }).first().click()
  await page.getByRole('tab', { name: 'All data1' }).click()
  const data = page.getByRole('table', { name: 'All data' })
  await expect(data.locator('tbody tr:has(td)')).toHaveCount(4)
  await expect(data.getByRole('row').filter({ hasText: 'Temp 1' })).toContainText('36 °C to 41 °C')

  // The new sensor is not wanted, then it is.
  const changes = page.getByRole('region', { name: 'Changes on the device' })
  await changes.getByRole('button', { name: 'Ignore it' }).click()
  const why = page.getByRole('dialog', { name: 'Ignore Temperature Temp 2' })
  await why.getByLabel('Why').fill('Empty slot')
  await why.getByRole('button', { name: 'Ignore', exact: true }).click()
  await expect(changes).toBeHidden()
  await page.getByLabel('Show').selectOption('Ignored')
  await expect(data.getByTitle(/^Ignored by .+: Empty slot$/)).toBeVisible()
  await data.getByRole('button', { name: 'Do not ignore Temperature Temp 2' }).click()
  await page.getByLabel('Show').selectOption('Not watched')
  await data.getByRole('button', { name: 'Watch Temperature Temp 2' }).click()
  await page.getByLabel('Show').selectOption('Watched')
  await data.getByRole('link', { name: 'The check of Temperature Temp 2' }).click()
  await expect(page.getByRole('heading', { level: 1 })).toContainText('Temperature Temp 2')
  await page.goBack()

  await page.getByLabel('Show').selectOption('Everything')
  await data.getByRole('link', { name: 'Graph of CPU' }).click()
  await expect(page).toHaveURL(/\/graphs\?values=\d+/)
})
