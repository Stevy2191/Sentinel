import type { Page } from '@playwright/test'
import { expect, test } from './test'

const head = (page: Page, name: string) => page.getByRole('table', { name: 'Problems' }).getByRole('columnheader', { name, exact: true })
const width = async (page: Page, name: string) => Math.round((await head(page, name).boundingBox())?.width ?? 0)
const over = (page: Page) => page.getByRole('table', { name: 'Problems' }).evaluate((t) => (t.parentElement?.scrollWidth ?? 0) - (t.parentElement?.clientWidth ?? 0))

test('columns are dragged, remembered, and put back', async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 800 })
  await page.goto('/problems')
  await expect(page.getByRole('link', { name: 'annex-dist-01' }).first()).toBeVisible()
  const usual = await width(page, 'Host')
  const edge = page.getByRole('separator', { name: 'Width of Host' })
  const box = (await edge.boundingBox())!
  await page.mouse.move(box.x + 4, box.y + 10)
  await page.mouse.down()
  await page.mouse.move(box.x + 84, box.y + 10, { steps: 4 })
  await page.mouse.up()
  await expect.poll(() => width(page, 'Host')).toBe(usual + 80)
  expect(await over(page)).toBeLessThanOrEqual(0)
  // It did not sort.
  await expect(page).toHaveURL('/problems')

  await page.reload()
  await expect.poll(() => width(page, 'Host')).toBe(usual + 80)
  await edge.focus()
  await page.keyboard.press('ArrowLeft')
  await expect.poll(() => width(page, 'Host')).toBe(usual + 64)
  await edge.dblclick()
  await expect.poll(() => width(page, 'Host')).toBe(usual)
})

test('a long text stays on one line and shows in full under the mouse', async ({ page }) => {
  const output = 'Traffic is on a backup path. '.repeat(20).trim()
  await page.route('**/api/v2/problems?*', async (route) => {
    const res = await route.fetch()
    const list = (await res.json()) as { items: Array<{ output: string; host: { name: string } }> }
    for (const p of list.items) {
      p.output = output
      p.host.name = 'HQ-CAMERA-SRV-01'
    }
    await route.fulfill({ response: res, json: list })
  })
  await page.setViewportSize({ width: 1440, height: 800 })
  await page.goto('/problems')
  const text = page.getByText(output).first()
  await expect(text).toBeVisible()
  expect((await text.boundingBox())?.height).toBeLessThan(25)
  expect((await page.getByRole('link', { name: 'HQ-CAMERA-SRV-01' }).first().boundingBox())?.height).toBeLessThan(25)
  expect(await over(page)).toBeLessThanOrEqual(0)
  await text.hover()
  await expect(page.locator('td[title]').first()).toHaveAttribute('title', new RegExp(output.slice(0, 60)))
})
