import { expect, test } from './test'

test('a token is made, shown once, works, and is revoked', async ({ page, playwright, baseURL }) => {
  await page.goto('/profile')
  await expect(page.getByRole('heading', { name: 'No tokens yet' })).toBeVisible()
  await page.getByRole('button', { name: '+ New token' }).click()
  const dialog = page.getByRole('dialog')
  await dialog.getByRole('textbox', { name: 'Name' }).fill('backup script')
  await dialog.getByLabel('Works for').selectOption('7 days')
  await dialog.getByRole('button', { name: 'Make token' }).click()
  const token = await dialog.getByLabel('Token', { exact: true }).innerText()
  expect(token).toMatch(/^sntl_/)
  await dialog.getByRole('button', { name: 'I saved it' }).click()

  // It works for a script, which has no session.
  const script = await playwright.request.newContext({ baseURL, storageState: { cookies: [], origins: [] }, extraHTTPHeaders: { Authorization: `Bearer ${token}` } })
  expect((await script.get('/api/v2/hosts')).status()).toBe(200)
  expect((await script.post('/api/v2/folders', { data: { parent_id: 1, name: 'x' } })).status()).toBe(403)

  await page.reload()
  await expect(page.getByRole('table', { name: 'Your API tokens' }).getByRole('row', { name: /^backup script/ })).toContainText('Read')
  // Administrators find everyone's under Admin.
  await page.goto('/admin/tokens')
  const row = page.getByRole('row', { name: /^backup script/ })
  await expect(row).toContainText('alex')
  await expect(row).toContainText('Read')
  await expect(row).toContainText(/In [67] days/)
  await expect(row).toContainText('just now')
  await expect(page.getByText(token)).toHaveCount(0)
  await page.getByRole('button', { name: 'Revoke backup script' }).click()
  await dialog.getByRole('button', { name: 'Revoke', exact: true }).click()
  await expect(page.getByRole('heading', { name: 'No tokens yet' })).toBeVisible()
  expect((await script.get('/api/v2/hosts')).status()).toBe(401)
  await script.dispose()
})
