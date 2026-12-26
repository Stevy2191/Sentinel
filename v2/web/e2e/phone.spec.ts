import { expect, test } from './test'

test.use({ viewport: { width: 390, height: 760 }, hasTouch: true, isMobile: true })

const PAGES = [
  '/', '/problems', '/hosts', '/services', '/outside', '/downtimes', '/dashboards', '/map', '/maps', '/sites', '/latency', '/tools/find/jacks', '/tools/network', '/tools/addresses', '/tools/configs', '/tools/configs?tab=rules',
  '/config/hosts/new', '/config/discovery', '/config/folders', '/config/rules', '/config/tags', '/config/credentials', '/config/profiles', '/config/integrations',
  '/alerting/actions', '/alerting/on-call', '/alerting/log', '/admin/users', '/admin/audit', '/admin/versions', '/admin/backups', '/admin/system', '/admin/settings', '/help',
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
