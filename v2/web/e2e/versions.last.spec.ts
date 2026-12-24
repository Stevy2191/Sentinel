import { expect, test } from './test'

test('a change is undone by going back to an earlier version', async ({ page }) => {
  test.setTimeout(90_000)
  const versions = page.getByRole('table', { name: 'Versions' })
  const top = versions.getByRole('row').nth(1)
  await page.goto('/admin/versions')
  await expect(top.getByRole('button', { name: /^Look/ })).toBeVisible({ timeout: 60_000 })
  // Until what the other tests did is saved too.
  await expect(async () => {
    await page.reload()
    await top.getByRole('button', { name: /^Look/ }).click()
    await expect(page.getByRole('dialog').getByText('The configuration is the same')).toBeVisible({ timeout: 3_000 })
  }).toPass({ timeout: 45_000 })
  await page.keyboard.press('Escape')
  await expect(page.getByRole('dialog')).toBeHidden()
  const before = (await top.getByRole('button', { name: /^Look/ }).getAttribute('aria-label')) ?? ''

  await page.request.post('/api/v2/folders', { data: { name: 'By mistake', parent_id: 1 } })
  await expect(top).toContainText('Folder By mistake added', { timeout: 45_000 })
  await expect(top).toContainText('alex')

  await versions.getByRole('button', { name: before }).click()
  const dialog = page.getByRole('dialog')
  await expect(dialog.getByRole('region', { name: 'What going back changes' }).getByRole('listitem')).toHaveText([/Folder By mistake\s+removed/])
  await dialog.getByRole('button', { name: 'Go back to this version' }).click()
  await expect(dialog).toBeHidden()
  await expect(top).toContainText('Went back to')
  await page.goto('/config/folders')
  await expect(page.getByText('All hosts').first()).toBeVisible()
  await expect(page.getByText('By mistake')).toHaveCount(0)
})
