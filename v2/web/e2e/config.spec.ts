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
