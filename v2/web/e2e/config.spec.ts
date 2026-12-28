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

test('System health shows every part', async ({ page }) => {
  await page.goto('/admin/system')
  const parts = page.getByRole('table', { name: 'Parts' })
  for (const part of ['Scheduler', 'Result intake', 'Trigger evaluator', 'Database', 'Backup']) {
    await expect(parts.getByRole('row', { name: new RegExp(`^${part}`) })).toBeVisible()
  }
  await expect(page.getByText('services on')).toBeVisible()
  await expect(page.getByText(/ free of /)).toHaveCount(2)
})

test('a sensitive change asks for the second step again, then goes on', async ({ page }) => {
  let confirmed = false
  let made = 0
  await page.route('**/api/v2/roles', async (route) => {
    if (route.request().method() !== 'POST') return route.fallback()
    if (!confirmed) return route.fulfill({ status: 403, json: { error: { code: 'mfa_step_up_required', message: 'Confirm it is you.' } } })
    made++
    return route.fulfill({ status: 201, json: { id: 99 } })
  })
  await page.route('**/api/v2/auth/mfa/step-up', (route) => {
    confirmed = true
    return route.fulfill({ status: 204 })
  })
  await page.goto('/admin/users?tab=roles')
  await page.getByRole('button', { name: '+ Role' }).click()
  await page.getByRole('dialog').getByRole('textbox', { name: 'Name' }).fill('Helper')
  await page.getByRole('button', { name: 'Add role' }).click()
  const confirm = page.getByRole('dialog', { name: 'Confirm it’s you' })
  await confirm.getByRole('textbox').first().fill('123456')
  await confirm.getByRole('textbox').first().press('Enter')
  await expect(page.getByRole('dialog')).toHaveCount(0)
  expect(made).toBe(1)
})
