import { expect, test } from './test'

test('shows a service: result, graph, thresholds and past', async ({ page }) => {
  const errors: string[] = []
  page.on('console', (m) => m.type() === 'error' && errors.push(m.text()))
  await page.goto('/services?q=core-sw-02')
  await page.getByRole('link', { name: 'Ping', exact: true }).click()
  await expect(page.getByRole('heading', { name: 'Ping', level: 1 })).toBeVisible()
  await expect(page.getByRole('navigation', { name: 'Where you are' })).toHaveText('Monitor / Hosts / core-sw-02 / Ping')
  // One item of the menu, the one that the line above names.
  await expect(page.getByRole('navigation', { name: 'Pages', exact: true }).locator('[aria-current=page]')).toHaveText('Hosts')
  await expect(page.getByRole('region', { name: 'Open problems' })).toContainText('Round trip 148 ms')
  await expect(page.getByRole('region', { name: 'Last result' })).toContainText('5 of 5 replies, jitter 22 ms.')
  await expect(page.getByRole('img', { name: /^Round trip: / })).toBeVisible()
  await page.getByRole('button', { name: '7 d' }).click()
  await expect(page.getByRole('region', { name: 'Graphs' })).toContainText('last 7 days')
  await page.getByRole('img', { name: /^Round trip: / }).hover()
  const row = page.getByRole('table', { name: 'Thresholds' }).getByRole('row', { name: /^Warning when slower than/ })
  await expect(row).toContainText('100 ms')
  await expect(row).toContainText('Default for Ping')
  await page.getByRole('navigation', { name: 'Where you are' }).getByRole('link', { name: 'core-sw-02' }).click()
  await expect(page.getByRole('heading', { name: 'core-sw-02', level: 1 })).toBeVisible()
  expect(errors).toEqual([])
})
