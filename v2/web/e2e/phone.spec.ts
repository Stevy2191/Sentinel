import type { Page } from '@playwright/test'
import { expect, test } from './test'

test.use({ viewport: { width: 390, height: 760 }, hasTouch: true, isMobile: true })

const PAGES = [
  '/', '/problems', '/hosts', '/services', '/outside', '/downtimes', '/dashboards', '/map', '/maps', '/sites', '/latency', '/reports', '/reports/saved/new?from=month', '/tools/find/jacks', '/tools/network', '/tools/addresses', '/tools/configs', '/tools/configs?tab=rules',
  '/config/hosts/new', '/config/discovery', '/config/folders', '/config/rules', '/config/tags', '/config/credentials', '/config/profiles', '/config/integrations',
  '/alerting/actions', '/alerting/on-call', '/alerting/log', '/admin/users', '/admin/auth', '/admin/audit', '/admin/versions', '/admin/backups', '/admin/system', '/admin/settings', '/help',
]

test('only the page scrolls on a phone, and nothing is wider than it', async ({ page }) => {
  test.setTimeout(90_000)
  for (const path of PAGES) {
    await page.goto(path)
    await expect(page.locator('main h1, main h2').first(), path).toBeVisible()
    await page.waitForLoadState('networkidle')
    const found = await page.evaluate(() => {
      const main = document.querySelector('main')!
      const boxes = [...main.querySelectorAll('div, ul, dl, section')].filter((e) => /auto|scroll/.test(getComputedStyle(e).overflowY) && e.scrollHeight > e.clientHeight + 2)
      return { boxes: boxes.map((e) => e.className), wider: main.scrollWidth - main.clientWidth }
    })
    expect(found, path).toEqual({ boxes: [], wider: 0 })
  }
})

test('filters and sorting are behind one button', async ({ page }) => {
  await page.goto('/hosts')
  await expect(page.getByLabel('State', { exact: true })).toBeHidden()
  await page.getByRole('button', { name: 'Filters' }).click()
  await page.getByLabel('Sort by').selectOption({ label: 'Sort: Host ▲' })
  await expect(page).toHaveURL('/hosts?sort=name')
  await page.getByLabel('State', { exact: true }).selectOption({ label: 'State: down' })
  await expect(page.getByRole('button', { name: /^Filters\s*1/ })).toBeVisible()
  await expect(page.getByRole('list', { name: 'Hosts' }).getByRole('listitem')).toHaveCount(1)
})

test('picks problems and acts on them', async ({ page }) => {
  await page.goto('/problems')
  await expect(page.getByRole('button', { name: 'Acknowledge' })).toHaveCount(0)
  const boxes = page.getByRole('list', { name: 'Problems' }).getByRole('checkbox')
  await boxes.nth(0).check()
  await boxes.nth(1).check()
  await expect(page.getByText('2 selected')).toBeInViewport()
  await page.getByRole('button', { name: 'Acknowledge' }).click()
  await expect(page.getByRole('dialog')).toBeVisible()
})

/** A map of one site, so tall that all of it is small on a phone. */
const tall = async (page: Page) => {
  await page.route(/\/api\/v2\/maps\/\d+\?/, async (r) => {
    const answer = await r.fetch()
    const map = (await answer.json()) as { drawing: { height: number } }
    map.drawing.height = Math.max(map.drawing.height, 1_000)
    await r.fulfill({ response: answer, json: map })
  })
  await page.goto('/map')
  await page.getByRole('combobox', { name: 'Go to a site or device' }).click()
  await page.getByRole('option', { name: /HQ/ }).click()
  return page.getByRole('group', { name: 'Map of HQ' })
}

test('the boxes of a small map have their names', async ({ page }) => {
  const map = await tall(page)
  await expect(map.getByRole('button', { name: /^core-sw-01,/ }).locator('text')).toHaveText(/^core.*01$/)
  await expect(page.getByRole('button', { name: 'Edit layout' })).toBeHidden()
  await page.getByRole('button', { name: 'Options' }).click()
  await expect(page.getByRole('button', { name: 'Edit layout' })).toBeVisible()
})

test('two fingers zoom the map', async ({ page, context }) => {
  const map = await tall(page)
  const box = map.getByRole('button', { name: /^core-sw-01,/ })
  const wide = async () => (await box.boundingBox())!.width
  await expect(box).toBeVisible()
  const before = await wide()
  const at = (await map.boundingBox())!
  const [x, y] = [at.x + at.width / 2, at.y + at.height / 2]
  const touch = await context.newCDPSession(page)
  const fingers = (type: 'touchStart' | 'touchMove', apart: number) =>
    touch.send('Input.dispatchTouchEvent', { type, touchPoints: [{ x: x - apart, y, id: 0 }, { x: x + apart, y, id: 1 }] })
  await fingers('touchStart', 30)
  await fingers('touchMove', 45)
  await fingers('touchMove', 60)
  await touch.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] })
  await expect.poll(wide).toBeGreaterThan(before * 1.7)
  // It chose nothing.
  await expect(page.getByRole('button', { name: 'Close' })).toHaveCount(0)
})
