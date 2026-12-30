import type { Page, Route } from '@playwright/test'
import { expect, test } from './test'

async function open(page: Page, name: string) {
  await page.goto(`/hosts?q=${name}`)
  await page.getByRole('link', { name, exact: true }).click()
  await expect(page.getByRole('heading', { name, level: 1 })).toBeVisible()
}

test('shows what is wrong with a host, and its past', async ({ page }) => {
  const errors: string[] = []
  page.on('console', (m) => m.type() === 'error' && errors.push(m.text()))
  await open(page, 'annex-dist-01')
  await expect(page.getByRole('navigation', { name: 'Where you are' })).toHaveText('Monitor / Hosts / annex-dist-01')
  // The host is down, and its checks with it.
  const problems = page.getByRole('region', { name: 'Open problems' })
  await expect(problems.getByRole('listitem')).toHaveCount(1)
  await expect(problems).toContainText('2 other checks are not OK because of this.')
  await problems.getByRole('button', { name: 'Show' }).click()
  await expect(problems.getByRole('listitem')).toHaveCount(3)
  await expect(page.getByRole('table', { name: 'Services' }).locator('tbody tr')).toHaveCount(2)

  await open(page, 'core-sw-01')
  await expect(page.getByRole('region', { name: 'Open problems' })).toBeHidden()
  await page.getByRole('button', { name: 'All history' }).click()
  await expect(page).toHaveURL(/\?tab=history$/)
  await expect(page.getByRole('table', { name: 'Problems' }).locator('tbody tr')).toHaveCount(2)
  await expect(page.getByRole('table', { name: 'State changes' }).locator('tbody tr')).toHaveCount(8)
  await expect(page.getByRole('list', { name: 'Changes' })).toContainText('alex added the host')
  expect(errors).toEqual([])
})

test('a host that is not there says so', async ({ page }) => {
  await page.goto('/hosts/999999')
  await expect(page.getByRole('heading', { name: 'Not found' })).toBeVisible()
  await page.getByRole('link', { name: 'All hosts' }).click()
  await expect(page).toHaveURL('/hosts')
})

test('a long past comes in pages that scroll in their own box', async ({ page }) => {
  const at = (n: number) => new Date(Date.now() - n * 60_000).toISOString()
  // 120 rows, given out in pages like the server does.
  const pages = (row: (n: number) => object) => (route: Route) => {
    const q = new URL(route.request().url()).searchParams
    const all = Array.from({ length: 120 }, (_, i) => row(120 - i))
    const from = Number(q.get('offset'))
    return route.fulfill({ json: { items: all.slice(from, from + Number(q.get('limit'))), total: all.length } })
  }
  await page.route(
    '**/api/v2/hosts/*/history?*',
    pages((id) => ({ id, at: at(121 - id), service_id: null, service: '', old_state: null, state: id % 2 ? 'DOWN' : 'UP', state_type: 'hard', output: `Change ${id}` })),
  )
  await page.route(
    '**/api/v2/hosts/*/problems?*',
    pages((id) => ({ id, service_id: null, service: '', trigger: '', severity: 'high', output: 'No replies.', opened_at: at(121 - id), closed_at: at(120 - id), close_note: '', times_fired: 1 })),
  )
  await open(page, 'core-sw-01')
  await page.getByRole('button', { name: 'All history' }).click()

  const problems = page.getByRole('group', { name: 'List of problems' })
  const changes = page.getByRole('group', { name: 'List of state changes' })
  const pager = page.getByRole('navigation', { name: 'Pages of state changes' })
  for (const list of [problems, changes]) {
    await expect(list.locator('tbody tr')).toHaveCount(50)
    expect((await list.boundingBox())?.height).toBe(384)
  }
  await expect(pager).toContainText('1 to 50 of 120')
  await expect(pager.getByRole('button', { name: 'Previous' })).toBeDisabled()

  // The keyboard scrolls the box; the column names stay in view.
  await changes.focus()
  await page.keyboard.press('End')
  await expect(changes.getByText('Change 71', { exact: true })).toBeInViewport()
  await expect(changes.getByRole('columnheader', { name: 'Output' })).toBeInViewport()

  // Another page starts at its top, and turns only its own list.
  await pager.getByRole('button', { name: 'Next' }).click()
  await expect(pager).toContainText('51 to 100 of 120')
  await expect(changes.getByText('Change 70', { exact: true })).toBeInViewport()
  await pager.getByRole('button', { name: 'Page 3' }).click()
  await expect(changes.locator('tbody tr')).toHaveCount(20)
  await expect(pager.getByRole('button', { name: 'Next' })).toBeDisabled()
  await expect(page.getByRole('navigation', { name: 'Pages of problems' })).toContainText('1 to 50 of 120')
  // A short list has no pages.
  await expect(page.getByRole('navigation', { name: 'Pages of changes' })).toBeHidden()
})
