import type { Page } from '@playwright/test'
import { expect, test } from './test'

const box = async (page: Page, name: string) => {
  const b = await page.getByRole('region', { name, exact: true }).boundingBox()
  if (!b) throw new Error(`${name} is not shown`)
  return { left: b.x, top: b.y, bottom: b.y + b.height }
}

// No blank space: what stands side by side ends at the same height.
test('the cards of the overview line up', async ({ page }) => {
  await page.goto('/')
  await expect(page.getByRole('list', { name: 'Open problems over time' })).toBeVisible()
  await expect(page.getByRole('table', { name: 'Availability' })).toBeVisible()
  await expect(async () => {
    const [chart, noisiest] = [await box(page, 'Open problems'), await box(page, 'Noisiest')]
    expect(noisiest.left).toBeGreaterThan(chart.left)
    expect(Math.abs(chart.bottom - noisiest.bottom)).toBeLessThan(2)
    const [availability, planned, fixed] = [await box(page, 'Availability'), await box(page, 'Planned downtime'), await box(page, 'Recently fixed')]
    expect(planned.top).toBeGreaterThan(availability.bottom)
    expect(Math.abs(fixed.top - availability.top)).toBeLessThan(2)
    expect(Math.abs(fixed.bottom - planned.bottom)).toBeLessThan(2)
  }).toPass()
})

test('availability adds up to the hosts of the top line', async ({ page }) => {
  await page.goto('/')
  const hosts = page.getByRole('region', { name: 'In short' }).getByText('Hosts', { exact: true }).locator('xpath=following-sibling::p[1]')
  const rows = page.getByRole('table', { name: 'Availability' }).locator('tbody tr td:nth-child(2)')
  await expect(rows.first()).toBeVisible()
  await expect(async () => {
    const sum = (await rows.allTextContents()).reduce((n, t) => n + Number(t.replaceAll(',', '')), 0)
    expect(sum).toBe(Number((await hosts.textContent())?.replaceAll(',', '')))
  }).toPass()
})
