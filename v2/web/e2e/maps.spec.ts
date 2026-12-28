import { expect, test } from './test'

test('the maps page shows where the sites are, and every map', async ({ page }) => {
  await page.goto('/sites')
  await page.getByRole('link', { name: 'Map view' }).click()
  await expect(page).toHaveURL(/\/maps$/)
  const map = page.getByRole('group', { name: 'Map of the sites' })
  await expect(map.getByRole('button', { name: /^HQ, / })).toBeVisible()
  await expect(map.getByRole('button', { name: /^Annex, / })).toBeVisible()
  // One without a position is not guessed.
  await expect(map.getByRole('button', { name: /^Data center/ })).toHaveCount(0)
  await page.getByRole('button', { name: '1 without a position' }).click()
  await page.getByRole('dialog', { name: 'Sites without a position' }).getByRole('button', { name: 'Data center' }).click()
  const dialog = page.getByRole('dialog', { name: /Data center/ })
  await dialog.getByLabel('Latitude').fill('39.75, -104.95')
  await expect(dialog.getByLabel('Latitude')).toHaveValue('39.75')
  await expect(dialog.getByLabel('Longitude')).toHaveValue('-104.95')
  await dialog.getByRole('button', { name: 'Cancel' }).click()

  await expect(page.getByRole('table', { name: 'Maps' }).getByRole('row', { name: /^All hosts .*down$/ })).toBeVisible()
  // Far out, sites are one spot; a click on it comes closer again.
  for (let i = 0; i < 10; i++) await page.getByRole('button', { name: 'Zoom out' }).click()
  await map.getByRole('button', { name: /^(Annex, HQ|HQ, Annex)\. The worst/ }).click()
  await map.getByRole('button', { name: /^HQ, / }).click()
  await expect(page.getByRole('heading', { name: 'HQ' })).toBeVisible()
})

test('nothing is loaded from outside until an administrator wants it', async ({ page }) => {
  const outside: string[] = []
  page.on('request', (r) => {
    if (!r.url().startsWith('http://127.0.0.1')) outside.push(r.url())
  })
  const res = await page.goto('/maps')
  expect(res?.headers()['content-security-policy']).toContain("img-src 'self' data:;")
  await expect(page.getByRole('group', { name: 'Map of the sites' }).getByRole('button', { name: /^HQ, / })).toBeVisible()
  expect(outside).toEqual([])
})
