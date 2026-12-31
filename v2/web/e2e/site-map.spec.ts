import { expect, test } from './test'

test('a map of several sites shows one box per site, and the links between them', async ({ page }) => {
  await page.goto('/map?folder=1')
  const show = page.getByRole('group', { name: 'Show' })
  await show.getByRole('button', { name: 'Sites', exact: true }).click()
  await expect(page).toHaveURL(/view=sites/)
  const map = page.getByRole('group', { name: 'Sites of All hosts' })
  await expect(map.getByRole('button', { name: /^HQ, core-sw-01/ })).toBeVisible()
  // Its main switch does not answer.
  await expect(map.getByRole('button', { name: /^Annex, .*down/ })).toBeVisible()
  await expect(map.getByRole('button', { name: /^Link (HQ to Annex|Annex to HQ), down/ })).toBeAttached()

  // It stays that way, here and on a TV.
  await page.goto('/map?folder=1')
  await expect(map).toBeVisible()
  await page.goto('/tv/map?folder=1')
  await expect(map).toBeVisible()
  await expect(page.getByText('✕ 1 down')).toBeVisible()

  await page.goto('/map?folder=1&view=links')
  const list = page.getByRole('table', { name: 'Links between sites' })
  await expect(list.getByRole('row').filter({ hasText: 'Dark fiber to Annex' })).toContainText('Annex')
  await page.getByRole('searchbox', { name: 'Filter the links' }).fill('nowhere')
  await expect(page.getByText('No link goes there.')).toBeVisible()

  // A site opens its own map.
  await page.goto('/map?folder=1&view=sites')
  await map.getByRole('button', { name: /^HQ, core-sw-01/ }).click()
  await expect(page.getByRole('group', { name: 'Map of HQ' })).toBeVisible()
  await page.getByRole('button', { name: 'All sites' }).click()
  await expect(map).toBeVisible()
})
