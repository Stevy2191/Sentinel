import type { Page } from '@playwright/test'
import { expect, test } from './test'

/** From now on the server has another web app than this tab. */
const update = (page: Page) =>
  page.route(
    (url) => url.pathname === '/',
    async (route) => {
      if (route.request().isNavigationRequest()) return route.fallback()
      const res = await route.fetch()
      await route.fulfill({ response: res, body: (await res.text()).replace(/index-[^"]+\.js/, 'index-newer.js') })
    },
  )

test('says that Sentinel was updated, and reloads only on a click', async ({ page }) => {
  const same = page.waitForResponse((r) => new URL(r.url()).pathname === '/' && !r.request().isNavigationRequest())
  await page.goto('/hosts')
  await same
  const reload = page.getByRole('button', { name: 'Reload' })
  await expect(reload).toHaveCount(0)

  await update(page)
  await page.reload()
  await expect(page.getByRole('status', { name: 'Updates', exact: true })).toHaveText('Sentinel was updated.Reload')
  const search = page.getByRole('searchbox')
  await search.fill('half typed')
  await page.waitForTimeout(1_000)
  await expect(search).toHaveValue('half typed')

  await Promise.all([page.waitForEvent('load'), reload.click()])
  await expect(page).toHaveURL(/\/hosts/)
})

test('a page whose code the update took away offers a reload, which opens it', async ({ page }) => {
  await page.goto('/hosts')
  await expect(page.getByRole('status', { name: /^Live$/ }).or(page.getByText('Live', { exact: true }))).toBeVisible()
  await update(page)
  await page.route('**/assets/Audit-*.js', (route) => route.fulfill({ status: 404 }))
  await page.getByRole('navigation', { name: 'Pages', exact: true }).getByRole('link', { name: 'Audit log' }).click()
  const sorry = page.getByRole('alert')
  await expect(sorry).toContainText('Sentinel was updated')
  await expect(page).toHaveURL('/admin/audit')

  await page.unrouteAll()
  await sorry.getByRole('button', { name: 'Reload' }).click()
  await expect(page.getByRole('heading', { level: 1, name: 'Audit log' })).toBeVisible()
})
