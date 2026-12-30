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

/** What Sentinel 1 left in browsers: it answers from what it saved, except
 * when a page is loaded, so loading the page again changes nothing. */
const OLD_WORKER = `
  self.addEventListener('install', () => self.skipWaiting())
  self.addEventListener('activate', (e) => e.waitUntil(self.clients.claim()))
  self.addEventListener('fetch', (e) => {
    if (e.request.mode === 'navigate' || new URL(e.request.url).pathname !== '/') return
    const saved = '<title>Sentinel</title><script type="module" src="/assets/index-sentinel1.js"></script>'
    e.respondWith(new Response(saved, { headers: { 'Content-Type': 'text/html' } }))
  })`

test('the worker that Sentinel 1 left in a browser goes, and with it the notice', async ({ page, context }) => {
  await context.route('**/sw.js', (route) => route.fulfill({ contentType: 'text/javascript', body: OLD_WORKER }))
  await page.goto('/hosts')
  await page.evaluate(async () => {
    const taken = new Promise((done) => navigator.serviceWorker.addEventListener('controllerchange', done))
    await navigator.serviceWorker.register('/sw.js')
    await taken
  })
  const reload = page.getByRole('button', { name: 'Reload' })
  await page.reload()
  await expect(reload).toBeVisible()

  await context.unroute('**/sw.js')
  await page.reload()
  await expect.poll(() => page.evaluate(async () => (await navigator.serviceWorker.getRegistrations()).length)).toBe(0)
  await expect(reload).toHaveCount(0)
  await page.reload()
  await expect(page.getByText('Live', { exact: true })).toBeVisible()
  await expect(reload).toHaveCount(0)
})
