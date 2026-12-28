import type { RouteFound, RouteHistory, RoutePoint, RouteStep } from '../src/outside/route'
import { expect, test } from './test'

type Page = import('@playwright/test').Page
const shot = (page: Page, name: string) => (process.env.SHOTS ? page.screenshot({ path: `${process.env.SHOTS}/${name}.png` }) : undefined)

const now = Math.floor(Date.now() / 1000)
const RUNS = 143
const CHANGED = 90
const at = (n: number) => now - (RUNS - n) * 600

// Slower and with loss for an hour, right after the provider took another way.
const points: RoutePoint[] = Array.from({ length: RUNS }, (_, i) => {
  const [bad, wave] = [i >= CHANGED && i < CHANGED + 8, 3 * Math.sin(i / 9) + Math.sin(i * 2.3)]
  const typical = (bad ? 96 : i >= CHANGED ? 38 : 27) + wave
  return { at: at(i + 1), route: i + 1, best: typical - 4, typical, worst: typical + (bad ? 70 : 9), lost: bad ? 20 : 0 }
})

const step = (number: number, address: string | null, name: string | null, typical: number | null, lost = 0, real = false): RouteStep => ({
  number, addresses: address ? [address] : [], name, lost, best: typical && typical * 0.9, typical, worst: typical && typical * 1.6, real_loss: real,
})

function route(id: number): RouteFound {
  const p = points[id - 1]!
  const [bad, newer] = [p.lost !== 0, id > CHANGED]
  return {
    id, at: p.at, address: '203.0.113.80', reached: true,
    steps: [
      step(1, '10.20.0.1', 'fw-hq-01.example.org', 0.6),
      step(2, '198.51.100.1', 'gw.provider-a.example.net', 4.1),
      step(3, '198.51.100.14', 'core1.provider-a.example.net', 6.8, 60),
      newer ? step(4, '192.0.2.41', 'edge2.carrier-c.example.net', bad ? 88 : 24, bad ? 20 : 0, bad) : step(4, '192.0.2.17', 'edge1.carrier-b.example.net', 14),
      newer ? step(5, '192.0.2.66', 'peer.carrier-c.example.net', bad ? 91 : 31, bad ? 20 : 0, bad) : step(5, '192.0.2.30', 'peer.carrier-b.example.net', 22),
      step(6, null, null, null, 100),
      step(7, '203.0.113.80', 'meet.example.org', p.typical, p.lost ?? 0, bad),
    ],
  }
}

const history: RouteHistory = {
  host: { id: 900, name: 'Example Meet' }, followed: true, error: '', end_answers: true, step: 600, points,
  changes: [
    { at: at(CHANGED + 1), route: CHANGED + 1, step: 5, before: '192.0.2.30', before_name: 'peer.carrier-b.example.net', now: '192.0.2.66', now_name: 'peer.carrier-c.example.net' },
    { at: at(CHANGED + 1), route: CHANGED + 1, step: 4, before: '192.0.2.17', before_name: 'edge1.carrier-b.example.net', now: '192.0.2.41', now_name: 'edge2.carrier-c.example.net' },
  ],
}

async function mock(page: Page, h: RouteHistory) {
  await page.route('**/api/v2/outside/900/route?*', (r) => r.fulfill({ json: h }))
  await page.route(/\/outside\/900\/route\/\d+$/, (r) => (r.request().url().includes('/api/') ? r.fulfill({ json: route(Number(r.request().url().split('/').at(-1))) }) : r.fallback()))
}

test('the way to a service, and where it changed', async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 900 })
  await mock(page, history)
  await page.goto('/outside/900/route')
  await expect(page.getByRole('heading', { name: 'Route to Example Meet' })).toBeVisible()
  const steps = page.getByRole('table', { name: 'Steps' }).locator('tbody tr')
  await expect(steps).toHaveCount(7)
  // A router that answers only some packets is not the trouble.
  await expect(steps.nth(2)).toContainText('60%')
  await expect(page.getByRole('table', { name: 'Steps' })).not.toContainText('✕')
  await shot(page, 'outside-route')

  await page.getByRole('region', { name: 'Changes' }).getByRole('button').click()
  await expect(steps.nth(3)).toContainText('edge2.carrier-c.example.net')
  await expect(steps.nth(3)).toContainText('✕ 20%')
  await shot(page, 'outside-route-change')
  await page.getByRole('button', { name: 'Earlier route' }).click()
  await expect(steps.nth(3)).toContainText('edge1.carrier-b.example.net')
  await page.getByRole('button', { name: 'Latest' }).click()
  await expect(page.getByRole('button', { name: 'Later route' })).toBeDisabled()

  await page.setViewportSize({ width: 390, height: 844 })
  await expect(steps).toHaveCount(7)
  await shot(page, 'outside-route-phone')
})

test('says when there is nothing to show', async ({ page }) => {
  await mock(page, { ...history, points: [], changes: [], error: 'Nothing on the way answered. A firewall may drop these packets.' })
  await page.goto('/outside/900/route')
  await expect(page.getByText('The last try found no route. Nothing on the way answered.')).toBeVisible()
  await expect(page.getByText('The first route takes a few minutes.')).toBeVisible()
})
