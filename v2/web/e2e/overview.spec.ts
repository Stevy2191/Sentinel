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
  const hosts = page.getByRole('region', { name: 'In short' }).getByRole('group', { name: 'Hosts' }).getByText(/^of [\d,]+ up$/)
  const rows = page.getByRole('table', { name: 'Availability' }).locator('tbody tr td:nth-child(2)')
  await expect(rows.first()).toBeVisible()
  await expect(async () => {
    const sum = (await rows.allTextContents()).reduce((n, t) => n + Number(t.replaceAll(',', '')), 0)
    expect(sum).toBe(Number((await hosts.textContent())?.replace(/\D/g, '')))
  }).toPass()
})

test('the panels name what is in trouble, and whether someone is on it', async ({ page }) => {
  await page.goto('/')
  const short = page.getByRole('region', { name: 'In short' })
  await expect(short).toContainText(/\d+ problems need someone\. \d+ more (is|are) acknowledged\. See them/)
  const hosts = short.getByRole('list', { name: 'Hosts in trouble' }).getByRole('listitem')
  await expect(hosts.first()).toContainText(/annex-dist-01down/)
  const services = short.getByRole('list', { name: 'Services in trouble' }).getByRole('listitem')
  await expect(services.first()).toContainText('2 services, because it is down')
  await expect(services.last()).toHaveText(/^\+\d+ more$/)
  await services.last().getByRole('link').click()
  await expect(page).toHaveURL('/services?state=critical,warning,unknown')
})

test('active problems take no room when there are none', async ({ page }) => {
  let none = true
  await page.route(/\/api\/v2\/problems\?.*acked=false/, async (route) => {
    if (!none) return route.fallback()
    const answer = await route.fetch()
    await route.fulfill({ response: answer, json: { ...(await answer.json()), items: [], total: 0, severities: {} } })
  })
  await page.goto('/')
  await expect(page.getByRole('region', { name: 'In short' })).toContainText(/\d+ open problems, all acknowledged\. See them/)
  await expect(page.getByRole('region', { name: 'Open problems' })).toBeVisible()
  await expect(page.getByRole('region', { name: 'Active problems' })).toHaveCount(0)
  none = false
  await page.reload()
  await expect(page.getByRole('region', { name: 'Active problems' })).toBeVisible()
})
