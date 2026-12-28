import type { Me } from '../src/api/types'
import { expect, test } from './test'

test('your profile offers the page your role starts on', async ({ page }) => {
  await page.route('**/api/v2/auth/me', async (route) => {
    const res = await route.fetch()
    const me = (await res.json()) as Me
    await route.fulfill({ response: res, json: { ...me, access: { ...me.access, start_page: '/problems' } } })
  })
  await page.goto('/profile')
  const start = page.getByLabel('Start page')
  await expect(start.locator('option:checked')).toHaveText('Use my role’s (Problems)')
  // The Overview is a choice of its own then.
  const saved = page.waitForRequest('**/api/v2/auth/preferences')
  await start.selectOption('Overview')
  await page.getByRole('button', { name: 'Save' }).click()
  expect((await saved).postDataJSON()).toEqual({ start_page: '/' })
  await expect(start.locator('option:checked')).toHaveText('Overview')
})
