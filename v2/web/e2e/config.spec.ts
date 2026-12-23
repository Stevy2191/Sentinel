import { expect, test } from './test'

test('the folder tree picks a folder, and the address keeps it', async ({ page }) => {
  await page.goto('/config/folders')
  await expect(page.getByRole('heading', { name: 'All hosts' })).toBeVisible()
  const tree = page.getByRole('navigation', { name: 'Folders' })
  await expect(tree.getByRole('link', { name: 'Data center site 5 hosts' })).toBeVisible()
  await tree.getByRole('link', { name: /^Data center/ }).click()
  await page.reload()
  await expect(page.getByRole('heading', { name: 'Data center' })).toBeVisible()
  await tree.getByRole('button', { name: 'Folders in All hosts' }).click()
  await expect(tree.getByRole('link', { name: /^Annex/ })).toBeHidden()
  await page.getByRole('link', { name: 'See its 5 hosts' }).click()
  await expect(page.getByText('1–5 of 5 hosts')).toBeVisible()
})

test('a setting is found among the rule sets', async ({ page }) => {
  await page.goto('/config/rules')
  await expect(page.getByRole('heading', { name: 'Intervals and attempts' })).toBeVisible()
  await page.getByLabel('Find a rule or setting').fill('zone')
  await expect(page.getByRole('heading', { name: 'Time zone' })).toBeVisible()
  await expect(page.getByRole('navigation', { name: 'Rule sets' }).getByRole('link')).toHaveCount(1)
  await page.getByLabel('Find a rule or setting').fill('nothing like it')
  await expect(page.getByText('Nothing matches “nothing like it”.')).toBeVisible()
})

test('a label leads to its hosts', async ({ page }) => {
  await page.goto('/config/tags')
  await page.getByRole('link', { name: '2 with rack' }).click()
  await expect(page.getByText('1–2 of 2 hosts')).toBeVisible()
})
