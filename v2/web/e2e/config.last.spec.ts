import { expect, test } from './test'

// Both are about all of the configuration.
test.describe.configure({ mode: 'serial' })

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

test('several changes wait, and go live together', async ({ page }) => {
  const dialog = page.getByRole('dialog')
  const waits = page.getByRole('button', { name: /changes? waits?$/ })
  await page.goto('/hosts')
  await page.getByRole('checkbox', { name: 'Select core-sw-01' }).check()
  await page.getByRole('button', { name: 'Bulk edit' }).click()
  await dialog.getByLabel('Set labels').fill('rack:B7')
  await dialog.getByRole('button', { name: 'Preview' }).click()
  await dialog.getByRole('button', { name: 'Later, with other changes' }).click()
  await expect(dialog).toBeHidden()
  await expect(waits).toHaveText('1 change waits')

  // With every change reviewed, a new folder waits too.
  await page.request.put('/api/v2/settings', { data: { changes: { 'changes.review_all': true } } })
  await page.goto('/config/folders')
  const held = await page.request.post('/api/v2/folders', { data: { name: 'Warehouse', parent_id: 1 } })
  expect(held.status()).toBe(202)
  await page.request.put('/api/v2/settings', { data: { changes: { 'changes.review_all': null } } })
  await page.reload()
  await waits.click()
  await expect(dialog).toContainText('Add folder: Warehouse')
  await expect(dialog).toContainText('Change host: core-sw-01')
  await expect(dialog).toContainText('rack')
  await dialog.getByRole('button', { name: 'Activate' }).click()
  await expect(dialog).toBeHidden()
  await expect(waits).toBeHidden()
  await expect(page.getByText('Warehouse').first()).toBeVisible()
})
