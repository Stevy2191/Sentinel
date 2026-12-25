import type { Page } from '@playwright/test'
import { expect, test } from './test'

const rows = (page: Page) => page.getByRole('table', { name: 'Problems' }).locator('tbody tr')

test.describe('problems', () => {
  test('lists the worst first, fills the page and never scrolls sideways', async ({ page }) => {
    const errors: string[] = []
    page.on('console', (m) => m.type() === 'error' && errors.push(m.text()))
    await page.setViewportSize({ width: 1200, height: 750 })
    await page.goto('/problems')
    const first = rows(page).first()
    await expect(first).toContainText('Disaster')
    await expect(first).toContainText('Host is down')
    await expect(first).toContainText('annex-dist-01')
    const size = await page.evaluate(() => {
      const main = document.querySelector('main')
      const footer = main?.querySelector('footer')
      const box = main?.querySelector('table')?.parentElement
      return main && footer && box ? { gap: main.getBoundingClientRect().bottom - footer.getBoundingClientRect().bottom, over: box.scrollWidth - box.clientWidth } : null
    })
    expect(size?.gap).toBeLessThan(40)
    expect(size?.over).toBeLessThanOrEqual(0)
    expect(errors).toEqual([])
  })

  test('says in the top bar and the page list how many are open', async ({ page }) => {
    await page.goto('/hosts')
    await expect(page.getByRole('navigation', { name: 'Pages', exact: true }).getByRole('link', { name: /^Problems \d+ open$/ })).toBeVisible()
    await page.getByRole('link', { name: /^Open problems: 1 disaster, \d+ high/ }).click()
    await expect(page).toHaveURL('/problems')
  })

  test('filters, looks back, and keeps it in the address', async ({ page }) => {
    await page.goto('/problems')
    await page.getByRole('searchbox').fill('sql-01')
    await expect(rows(page)).toHaveCount(1)
    await expect(page).toHaveURL('/problems?q=sql-01')
    await page.goto('/problems?q=core-sw-01')
    await expect(page.getByRole('heading', { name: 'No problem matches' })).toBeVisible()
    await page.getByLabel('Show', { exact: true }).selectOption({ label: 'Show: history' })
    await expect(rows(page)).toHaveCount(2)
    await expect(rows(page).first()).toContainText('Ended')
    await page.goto('/problems?q=certificate')
    await expect(rows(page).first()).toContainText('alex')
    await page.getByLabel('Show acknowledged').uncheck()
    await expect(page.getByRole('heading', { name: 'No problem matches' })).toBeVisible()
  })

  test('history has the newest first, open problems the worst', async ({ page }) => {
    const started = page.getByRole('columnheader', { name: 'Started' })
    await page.goto('/problems')
    await expect(rows(page).first()).toContainText('Disaster')
    await expect(started).not.toHaveAttribute('aria-sort')
    const history = page.waitForResponse((r) => r.url().includes('state=closed'))
    await page.getByLabel('Show', { exact: true }).selectOption({ label: 'Show: history' })
    const { items } = (await (await history).json()) as { items: Array<{ opened_at: string }> }
    const times = items.map((p) => Date.parse(p.opened_at))
    expect(times.length).toBeGreaterThan(1)
    expect(times).toEqual([...times].sort((a, b) => b - a))
    await expect(started).toHaveAttribute('aria-sort', 'descending')
    await expect(page).toHaveURL('/problems?state=closed')
    await started.getByRole('button').click()
    await expect(started).toHaveAttribute('aria-sort', 'ascending')
    await started.getByRole('button').click()
    await expect(started).toHaveAttribute('aria-sort', 'descending')
  })

  test('a viewer only looks', async ({ page }) => {
    await page.route('**/api/v2/auth/me', async (route) => {
      const res = await route.fetch()
      const me = (await res.json()) as { access: object }
      await route.fulfill({ response: res, json: { ...me, access: { ...me.access, permissions: [], grants: [], admin: false, tokens: false } } })
    })
    await page.goto('/problems')
    await expect(rows(page).first()).toBeVisible()
    await expect(page.getByRole('button', { name: 'Acknowledge selected' })).toHaveCount(0)
    await expect(page.getByRole('checkbox', { name: /^Select/ })).toHaveCount(0)
  })
})
