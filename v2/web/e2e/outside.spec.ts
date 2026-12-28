import type { OutsideService, OwnCheck } from '../src/outside/outside'
import { expect, test } from './test'

type Page = import('@playwright/test').Page
const shot = (page: Page, name: string) => (process.env.SHOTS ? page.screenshot({ path: `${process.env.SHOTS}/${name}.png` }) : undefined)

const now = Math.floor(Date.now() / 1000)
const own = (name: string, ms: number | null, over: Partial<OwnCheck> = {}): OwnCheck => ({ service_id: 1, name, state: 'OK', state_type: 'hard', output: 'OK: fine.', now_ms: ms, usual_ms: ms, ...over })
const fine = { from: now - 86_400, to: now, state: 'OK' as const }

function services(host: number): OutsideService[] {
  const says = (state: string, text: string) => ({ service_id: 2, state, says: `${state}: ${text}`, since: now - 5400, at: now - 60 })
  const of = (name: string, over: Partial<OutsideService>): OutsideService => ({
    host: { id: 0, name }, state: 'enabled', affects: '', follow_route: true, page: 'https://status.example.org/', theirs: says('OK', 'They report no trouble.'), ours: [], verdict: 'fine', others: 4, others_failing: 0, since: null, problems: 0, open: [], day: [fine], ...over,
  })
  return [
    of('Example Calls', { host: { id: 900, name: 'Example Calls' }, affects: 'Phones', ours: [own('calls.example.org', 84)] }),
    of('Example Desk', { host: { id: 901, name: 'Example Desk' }, affects: 'Ticketing', ours: [own('desk.example.org', 180)], theirs: says('WARNING', 'They report: Reports degraded performance.'), verdict: 'them_unfelt', since: now - 5400 }),
    of('Example Meet', {
      host: { id: host, name: 'Example Meet' }, affects: 'Meetings, chat', theirs: says('WARNING', 'They report: Meetings partial outage. Some people cannot join meetings.'),
      ours: [own('meet.example.org', 2400, { state: 'WARNING', output: 'WARNING: 200 OK in 2,400 ms (limit 2,000 ms).', usual_ms: 300 }), own('meet.example.org/chat', 210)],
      verdict: 'them', since: now - 5400, problems: 2, open: [{ id: 1, severity: 'high', opened: now - 5400, by: null }, { id: 2, severity: 'warning', opened: now - 5000, by: 'sam' }], day: [{ ...fine, to: now - 5400 }, { from: now - 5400, to: now, state: 'WARNING' }],
    }),
    of('Provider A', { host: { id: 903, name: 'Provider A' }, affects: 'Everything outside', page: '', theirs: null, ours: [own('198.51.100.1', 9.2)], day: [{ ...fine, to: now - 60_000 }, { from: now - 60_000, to: now - 59_000, state: 'CRITICAL' }, { from: now - 59_000, to: now, state: 'OK' }] }),
    of('Website host', { host: { id: 904, name: 'Website host' }, affects: 'Website, payments', theirs: null, ours: [own('www.example.org', null, { state: 'CRITICAL', output: 'CRITICAL: No answer within 10 seconds.' })], verdict: 'unclear', since: now - 300, open: [{ id: 3, severity: 'high', opened: now - 300, by: 'alex' }], day: [{ ...fine, to: now - 300 }, { from: now - 300, to: now, state: 'CRITICAL' }] }),
  ]
}

const host = async (page: Page) => {
  const all = (await (await page.request.get('/api/v2/problems?limit=50')).json()) as { items: Array<{ host: { id: number; name: string } }> }
  return all.items.find((p) => p.host.name === 'sql-01')!.host.id
}

test('is it them or us', async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 860 })
  const id = await host(page)
  await page.route('**/api/v2/outside', (r) => r.fulfill({ json: services(id) }))
  await page.goto('/outside')
  const banner = page.getByRole('region', { name: 'Example Meet: it’s them' })
  await expect(banner).toContainText('Some people cannot join meetings. Our own checks fail too.')
  await expect(banner.getByRole('link', { name: '2 problems' })).toHaveAttribute('href', `/problems?host_id=${id}`)
  const rows = page.getByRole('table', { name: 'Outside services' }).locator('tbody tr')
  await expect(rows.nth(0)).toContainText('Example Meet')
  await expect(rows.nth(0)).toContainText('2,400 ms (usually 300 ms)')
  await expect(rows.nth(1)).toContainText('Everything else works from here')
  await expect(rows.nth(1)).toContainText('No open status feed')
  await expect(rows.nth(2)).toContainText('Them, not felt here')
  await expect(rows.filter({ hasText: 'Provider A' }).getByRole('img')).toHaveAccessibleName('Provider A, last 24 hours: trouble for 17 min')
  // Its problem, and who has it.
  await expect(rows.nth(0).getByRole('link', { name: /^2 problems, ?for 1 h 30 min$/ })).toHaveAttribute('href', `/problems?host_id=${id}`)
  await expect(rows.nth(1).getByRole('link', { name: 'for 5 min' })).toHaveAttribute('href', '/problems/3')
  await expect(rows.nth(1)).toContainText('✓ alex')
  await rows.nth(0).getByRole('button', { name: 'Acknowledge Example Meet' }).click()
  await expect(page.getByRole('dialog', { name: 'Acknowledge the problem' })).toBeVisible()
  await page.keyboard.press('Escape')
  // Nothing is cut off at the right.
  const box = page.getByRole('table', { name: 'Outside services' }).locator('..')
  expect(await box.evaluate((e) => e.scrollWidth - e.clientWidth)).toBeLessThanOrEqual(0)
  // The name leads to the service's page, and the route is an action of its own.
  await expect(rows.nth(0).getByRole('cell').first()).toHaveText('Example MeetMeetings, chat')
  await expect(rows.nth(0).getByRole('link', { name: 'View route to Example Meet' })).toHaveAttribute('href', `/outside/${id}/route`)
  await shot(page, 'outside')
  await page.setViewportSize({ width: 390, height: 844 })
  await expect(banner).toBeVisible()
  await shot(page, 'outside-phone')

  await page.setViewportSize({ width: 1512, height: 860 })
  // Of the open ones, those on sql-01 stand for the outside service's.
  await page.route(/api\/v2\/problems\?/, async (r) => {
    const answer = await r.fetch()
    const json = (await answer.json()) as { items: Array<{ host: { id: number }; outside: boolean }>; outside: Record<string, number> }
    for (const p of json.items) p.outside = p.host.id === id
    json.items.sort((a, b) => Number(a.outside) - Number(b.outside))
    await r.fulfill({ json: { ...json, outside: { high: 1 } } })
  })
  await page.goto('/problems')
  const list = page.getByRole('table', { name: 'Problems' })
  await expect(list.getByRole('rowheader', { name: /On our side|Outside services/ }).or(list.locator('th[scope=colgroup]'))).toHaveText([/^On our side\d+$/, 'Outside services1'])
  const menu = page.getByRole('navigation', { name: 'Pages' })
  await expect(menu.getByRole('link', { name: 'Outside services 1 open' })).toBeVisible()
  const asked = page.waitForRequest((r) => r.url().includes('outside=false'))
  await page.getByRole('checkbox', { name: 'Show outside services' }).uncheck()
  await asked
  await page.getByRole('checkbox', { name: 'Show outside services' }).check()
  const row = page.getByRole('row').filter({ hasText: 'sql-01' }).first()
  await expect(row.getByRole('link', { name: 'Them' })).toHaveAttribute('href', '/outside')
  await expect(page.getByRole('table', { name: 'Problems' }).getByRole('link', { name: 'Them' })).toHaveCount(await page.getByRole('row').filter({ hasText: 'sql-01' }).count())
  await shot(page, 'outside-problems')
})

test('when several fail, it looks like us', async ({ page }) => {
  await page.route('**/api/v2/outside', (r) => r.fulfill({ json: services(1).map((s, i) => (i < 2 ? { ...s, verdict: 'us', theirs: null, others: 4, others_failing: 3 } : { ...s, verdict: 'fine' })) }))
  await page.goto('/outside')
  await expect(page.getByRole('region', { name: 'It looks like us' })).toContainText('Example Calls, Example Desk cannot be reached')
  await expect(page.getByText('3 of 4 others fail from here too')).toHaveCount(2)
})
