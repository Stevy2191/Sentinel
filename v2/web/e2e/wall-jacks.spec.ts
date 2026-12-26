import { expect, test } from './test'

test('a device by its wall jack', async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 860 })
  await page.goto('/tools/find')
  await page.getByRole('searchbox', { name: 'Find' }).fill('1a-02')
  await page.getByRole('searchbox', { name: 'Find' }).press('Enter')
  const main = page.getByRole('main')
  await expect(page.getByRole('heading', { name: 'pc-front-desk.example.org' })).toBeVisible()
  await expect(page.getByRole('list', { name: 'Wall jacks that fit' })).toContainText('Room 101, jack 1A-02: core-sw-02 0/2')
  await expect(main).toContainText('Wall jack')
  await expect(page.getByRole('table', { name: 'Where it has been' })).toContainText('Room 214, jack 2B-17')
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/jack-find.png` })

  // One with nothing on it.
  await page.getByRole('searchbox', { name: 'Find' }).fill('room 122')
  await page.getByRole('searchbox', { name: 'Find' }).press('Enter')
  await expect(page.getByRole('heading', { name: 'Nothing is plugged in there now' })).toBeVisible()
  await expect(main).toContainText('Room 122, jack 1A-12')

  await page.getByRole('link', { name: 'Wall jacks', exact: true }).click()
  const rows = page.getByRole('table', { name: 'Wall jacks' }).locator('tbody tr')
  await expect(rows).toHaveCount(6)
  await page.getByRole('searchbox', { name: 'Find a wall jack' }).fill('annex 214')
  await expect(rows).toHaveCount(1)
  const file = page.waitForEvent('download')
  await page.getByRole('button', { name: 'Export' }).click()
  expect((await file).suggestedFilename()).toBe('wall-jacks.csv')
  await page.getByRole('searchbox', { name: 'Find a wall jack' }).fill('')
  await expect(rows).toHaveCount(6)
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/jacks.png` })
})
