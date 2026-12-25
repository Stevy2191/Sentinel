import { expect, test } from './test'

const shot = (page: import('@playwright/test').Page, name: string) => (process.env.SHOTS ? page.screenshot({ path: `${process.env.SHOTS}/${name}.png` }) : undefined)

test('latency targets as bands, and one of them up close', async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 860 })
  await page.goto('/latency')
  const row = (name: string) => page.getByRole('table', { name: 'Latency targets' }).getByRole('row').filter({ hasText: name })
  await expect(row('Provider A router')).toContainText('Fiber, HQ')
  await expect(row('Provider A router')).toContainText('198.51.100.1')
  await expect(row('Provider B router')).toContainText(/✕ 0\.\d%/)
  await expect(row('Cloud backup').getByRole('img')).toHaveAccessibleName(/typically \d/)
  await shot(page, 'latency')

  await row('Provider B router').getByRole('link').click()
  await expect(page.getByRole('heading', { name: 'Provider B router' })).toBeVisible()
  await expect(page.getByRole('region', { name: 'Graph' })).toContainText('Warning when 10% is lost or the typical time is 100 ms')
  const chart = page.getByRole('img', { name: 'Time and loss of the pings' })
  const box = (await chart.boundingBox())!
  await page.mouse.move(box.x + box.width * 0.4, box.y + 60)
  await expect(page.getByRole('definition').filter({ hasText: 'worst' })).toContainText('ms')
  await shot(page, 'latency-target')
  await page.mouse.down()
  await page.mouse.move(box.x + box.width * 0.6, box.y + 60, { steps: 4 })
  await page.mouse.up()
  await expect(page).toHaveURL(/from=\d+&to=\d+/)
  await page.getByRole('button', { name: 'Back to the last 24 hours' }).click()
  await expect(page).not.toHaveURL(/from=/)
  await expect(page.getByRole('link', { name: 'MTR' })).toHaveAttribute('href', /tool=mtr&target=203\.0\.113\.1/)
})

test('latency on a phone', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto('/latency')
  await expect(page.getByRole('link', { name: 'Provider A router' })).toBeVisible()
  await shot(page, 'latency-phone')
  await page.getByRole('link', { name: 'Provider A router' }).click()
  await expect(page.getByRole('img', { name: 'Time and loss of the pings' })).toBeVisible()
  await shot(page, 'latency-target-phone')
})
