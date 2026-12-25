import { expect, test } from './test'

test('tidying up a map can be undone', async ({ page }) => {
  await page.goto('/map')
  await page.getByRole('button', { name: 'Map settings' }).click()
  const settings = page.getByRole('dialog', { name: 'Map settings' })
  await settings.getByRole('button', { name: 'Tidy up' }).click()
  await expect(settings).toContainText('Tidied up just now by alex')
  await settings.getByRole('button', { name: 'Undo' }).click()
  await expect(settings).not.toContainText('Tidied up')
})
