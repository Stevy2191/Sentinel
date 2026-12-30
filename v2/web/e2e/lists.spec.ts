import { readFileSync } from 'node:fs'
import type { Page } from '@playwright/test'
import { expect, test } from './test'
import { sql } from './seed'

const rows = (page: Page, name: string) => page.getByRole('table', { name }).locator('tbody tr:not(:has(th))')

/** Leaves the Hosts list with a column that is hidden to begin with. */
async function showColumns(page: Page, name: string) {
  await page.goto('/hosts')
  await page.getByRole('button', { name: 'View' }).click()
  await page.getByRole('checkbox', { name, exact: true }).check()
  await page.keyboard.press('Escape')
}

test.describe('hosts', () => {
  test('lists the worst first, fills the page and counts all', async ({ page }) => {
    const errors: string[] = []
    page.on('console', (m) => m.type() === 'error' && errors.push(m.text()))
    await page.goto('/hosts')
    const first = rows(page, 'Hosts').first()
    await expect(first).toContainText('Down')
    await expect(first).toContainText('annex-dist-01')
    await expect(first).toContainText('2 critical')
    // Everything is on one page: the count is in the tab, and no footer takes a row's place.
    await expect(page.getByRole('navigation', { name: 'Parts of Hosts' }).getByRole('link', { name: 'All hosts 16', exact: true })).toBeVisible()
    await expect(page.getByRole('status').filter({ hasText: '1–16 of 16 hosts' })).toHaveCount(1)
    const { gap, top, rowsSeen } = await page.evaluate(() => {
      const main = document.querySelector('main')!.getBoundingClientRect()
      const table = document.querySelector('main table')!
      const box = table.parentElement!.parentElement!.getBoundingClientRect()
      const seen = [...table.querySelectorAll('tr[data-row]')].filter((r) => r.getBoundingClientRect().bottom <= main.bottom)
      return { gap: main.bottom - box.bottom, top: box.top - main.top, rowsSeen: seen.length }
    })
    // One row of controls, then the list.
    expect(top).toBeLessThan(80)
    expect(rowsSeen).toBe(16)
    expect(gap).toBeGreaterThanOrEqual(0)
    expect(gap).toBeLessThan(40)
    expect(errors).toEqual([])
  })

  test('shows the last 24 hours of each host', async ({ page }) => {
    await page.goto('/hosts?q=backup-01')
    const row = rows(page, 'Hosts').first()
    const bars = row.getByRole('img', { name: 'backup-01. Last 24 hours: down for 15 min' })
    await expect(row).toContainText('98.95%')
    await bars.locator('[data-state=down]').last().hover()
    await expect(page.getByRole('tooltip')).toHaveText(/Down \d\d:\d\d to \d\d:\d\d \(4 min\)/)
    await page.getByRole('searchbox').fill('ahv-04')
    // Down while that was planned: not an outage.
    await expect(rows(page, 'Hosts').getByRole('img', { name: 'ahv-04. Last 24 hours: planned downtime for 2 h 30 min' })).toBeVisible()
    await expect(rows(page, 'Hosts').first()).toContainText('100%')
  })

  test('keeps filters and sorting in the address', async ({ page }) => {
    await page.goto('/hosts')
    await page.getByRole('searchbox').fill('annex')
    await expect(page).toHaveURL('/hosts?q=annex')
    await page.getByRole('button', { name: 'Filters' }).click()
    await page.getByRole('dialog', { name: 'Filter the hosts' }).getByLabel('State', { exact: true }).selectOption({ label: 'Unreachable' })
    await page.keyboard.press('Escape')
    await expect(page.getByRole('button', { name: /^Filters\s*1/ })).toBeVisible()
    await expect(rows(page, 'Hosts')).toHaveCount(2)
    await expect(page.getByRole('link', { name: 'All hosts 2 of 16', exact: true })).toBeVisible()
    await page.getByRole('button', { name: 'Host', exact: true }).click()
    await page.getByRole('button', { name: 'Host', exact: true }).click()
    await expect(page).toHaveURL('/hosts?q=annex&state=unreachable&sort=name&dir=desc')
    await expect(rows(page, 'Hosts').first()).toContainText('annex-fs-01')
    await page.reload()
    await expect(rows(page, 'Hosts').first()).toContainText('annex-fs-01')
    await page.getByRole('link', { name: 'annex-fs-01' }).click()
    await expect(page.getByRole('heading', { name: 'annex-fs-01', level: 1 })).toBeVisible()
    await page.goBack()
    await expect(page.getByRole('searchbox')).toHaveValue('annex')
  })

  test('groups by site, the one in trouble first', async ({ page }) => {
    await page.goto('/hosts')
    await expect(rows(page, 'Hosts')).toHaveCount(16)
    const heads = page.getByRole('table', { name: 'Hosts' }).locator('tbody th')
    await expect(heads).toHaveCount(0)
    await page.getByLabel('Group by').selectOption({ label: 'Group by: site' })
    await expect(heads).toHaveText(['Annex3', 'Data center5', 'HQ8'])
    await expect(page).toHaveURL('/hosts?group=site')
    await page.getByLabel('Group by').selectOption({ label: 'Group by: nothing' })
    await expect(heads).toHaveCount(0)
    // From before lists were ungrouped to begin with.
    await page.goto('/hosts?group=none')
    await expect(rows(page, 'Hosts')).toHaveCount(16)
    await expect(page.getByLabel('Group by')).toHaveValue('')
  })

  test('sorts, groups and filters by kind', async ({ page }) => {
    await page.goto('/hosts')
    await page.getByRole('button', { name: 'Kind', exact: true }).click()
    await expect(page).toHaveURL('/hosts?sort=kind')
    await expect(rows(page, 'Hosts')).toHaveCount(16)
    const kind = async () => rows(page, 'Hosts').locator('td:nth-child(4)').allTextContents()
    await expect.poll(async () => (await kind())[0]).toBe('Access switch')
    const sorted = await kind()
    expect(sorted).toEqual([...sorted].sort((a, b) => a.localeCompare(b, 'en')))
    await page.getByLabel('Group by').selectOption({ label: 'Group by: kind' })
    await expect(page.getByRole('table', { name: 'Hosts' }).locator('tbody th').first()).toHaveText(/^Access switch\d+$/)
    await page.getByRole('button', { name: 'Filters' }).click()
    await page.getByRole('dialog', { name: 'Filter the hosts' }).getByLabel('Kind').selectOption('Core switch')
    await expect(page).toHaveURL(/kind=Core\+switch/)
    await expect.poll(async () => [...new Set(await kind())]).toEqual(['Core switch'])
    await page.getByRole('button', { name: 'Clear filters' }).click()
    await expect(rows(page, 'Hosts')).toHaveCount(16)
  })

  test('no filter cuts off its choice', async ({ page }) => {
    for (const path of ['/hosts', '/hosts?group=kind', '/services', '/services?kind=domain']) {
      await page.goto(path)
      const filters = path.startsWith('/hosts') ? page.getByLabel('Group by') : page.getByRole('search').getByRole('combobox')
      await expect(filters.first()).toBeVisible()
      // The width the shown choice needs, next to what the box gives it beside its arrow.
      const cut = await filters.evaluateAll((all) =>
        all.flatMap((el) => {
          const select = el as HTMLSelectElement
          const style = getComputedStyle(select)
          const pen = document.createElement('canvas').getContext('2d')
          if (!pen) throw new Error('no canvas')
          pen.font = style.font
          const text = select.selectedOptions[0]?.text ?? ''
          const room = select.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight) - 16
          return pen.measureText(text).width > room ? [text] : []
        }),
      )
      expect(cut, path).toEqual([])
    }
  })

  test('filters by tag and downloads what matches', async ({ page }) => {
    await page.goto('/hosts')
    await page.getByRole('button', { name: 'Filters' }).click()
    await page.getByRole('dialog', { name: 'Filter the hosts' }).getByLabel('Environment').selectOption({ index: 2 })
    await expect(page.getByRole('heading', { name: 'No host matches' })).toBeVisible()
    await page.goto('/hosts?q=annex')
    await expect(rows(page, 'Hosts')).toHaveCount(3)
    await page.getByRole('button', { name: 'View' }).click()
    const download = page.waitForEvent('download')
    await page.getByRole('link', { name: 'Export CSV' }).click()
    const file = await download
    expect(file.suggestedFilename()).toBe('hosts.csv')
    expect(readFileSync(await file.path(), 'utf8').trim().split('\r\n')).toHaveLength(4)
  })

  test('shows its own tags first, and the others on request', async ({ page }) => {
    await showColumns(page, 'Tags')
    await page.goto('/hosts?q=sql-01')
    const row = rows(page, 'Hosts').first()
    await expect(row.getByText('Role: server')).toHaveAttribute('title', 'Role: server, set on this host')
    // The rest of its tags are one click away, so the row keeps to one line.
    await expect(row).not.toContainText('Environment')
    await row.getByRole('button', { name: /^\+\d$/ }).click()
    const all = page.getByRole('dialog', { name: 'All tags of sql-01' })
    await expect(all.getByRole('listitem').filter({ hasText: 'Environment: production' })).toContainText('default')
  })

  test('changes many hosts after a preview', async ({ page }) => {
    await showColumns(page, 'Labels')
    await page.goto('/hosts?q=ahv')
    await page.getByRole('checkbox', { name: 'Select ahv-01' }).check()
    await expect(page.getByText('1 selected')).toBeVisible()
    await page.getByRole('checkbox', { name: 'Select every row on this page' }).check()
    await page.getByRole('button', { name: 'Bulk edit' }).click()
    const dialog = page.getByRole('dialog', { name: 'Change 2 hosts' })
    await expect(dialog.getByRole('button', { name: 'Preview' })).toBeDisabled()
    await dialog.getByLabel('Set labels').fill('cluster')
    await expect(dialog.getByText('is not a label')).toBeVisible()
    const cluster = `c${Date.now()}`
    await dialog.getByLabel('Set labels').fill(`cluster:${cluster}`)
    await dialog.getByLabel('Setting', { exact: true }).selectOption({ label: 'Check every' })
    await dialog.getByLabel('Seconds').fill('5')
    await dialog.getByRole('button', { name: 'Preview' }).click()
    await dialog.getByLabel('Seconds').fill('120')
    await dialog.getByRole('button', { name: 'Preview' }).click()
    const check = page.getByRole('dialog', { name: 'Check what changes' })
    await expect(check.getByText(cluster)).toHaveCount(2)
    await check.getByRole('button', { name: 'Apply' }).click()
    await expect(page.getByText('2 hosts changed')).toBeVisible()
    await expect(rows(page, 'Hosts').first()).toContainText(`cluster:${cluster}`)
  })

  test('says so when nothing matches', async ({ page }) => {
    await page.goto('/hosts?q=nothing-like-this')
    await expect(page.getByRole('heading', { name: 'No host matches' })).toBeVisible()
    await page.getByRole('button', { name: 'Show all hosts' }).click()
    await expect(rows(page, 'Hosts')).toHaveCount(16)
    await expect(page.getByRole('searchbox')).toHaveValue('')
  })

  test('hides a column and remembers it', async ({ page }) => {
    await showColumns(page, 'Site')
    await expect(page.getByRole('columnheader', { name: 'Site' })).toBeVisible()
    await page.getByRole('button', { name: 'View' }).click()
    await page.getByRole('checkbox', { name: 'Address' }).uncheck()
    await page.keyboard.press('Escape')
    await page.reload()
    await expect(rows(page, 'Hosts')).toHaveCount(16)
    await expect(page.getByRole('columnheader', { name: 'Address' })).toHaveCount(0)
    await expect(page.getByRole('columnheader', { name: 'Site' })).toBeVisible()
  })

  test('saves a view of the hosts', async ({ page }) => {
    await page.goto('/hosts?sort=kind')
    await page.getByRole('button', { name: 'View' }).click()
    await page.getByLabel('Save what you see as').fill('By kind')
    await page.getByRole('button', { name: 'Save view' }).click()
    await page.getByRole('button', { name: 'Default', exact: true }).click()
    await expect(page).toHaveURL('/hosts')
    await page.getByRole('button', { name: 'View' }).click()
    await page.getByRole('button', { name: 'By kind', exact: true }).click()
    await expect(page).toHaveURL('/hosts?sort=kind')
    await page.getByRole('button', { name: 'View' }).click()
    await page.getByRole('button', { name: 'Delete the view By kind' }).click()
    await expect(page.getByRole('button', { name: 'By kind', exact: true })).toHaveCount(0)
  })

  test('shows cards on a phone', async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 })
    await page.goto('/hosts')
    await expect(page.getByRole('list', { name: 'Hosts' }).getByRole('listitem').first()).toContainText('annex-dist-01')
    expect(await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth)).toBeLessThanOrEqual(0)
  })
})

test.describe('services', () => {
  test('shows a graph of the last day at a service', async ({ page }) => {
    await page.goto('/services?q=web-01')
    await page.getByRole('link', { name: 'Website' }).hover()
    const graph = page.getByRole('tooltip')
    await expect(graph.getByRole('img', { name: /Response time: .* ms at the end/ })).toBeVisible()
    await page.mouse.move(0, 0)
    await expect(graph).toBeHidden()
    await page.getByRole('link', { name: 'Ping' }).focus()
    await expect(graph.getByRole('img')).toHaveCount(2)
    await page.keyboard.press('Escape')
    await expect(graph).toBeHidden()
  })

  test('saves, opens and deletes a view', async ({ page }) => {
    await page.goto('/services?state=critical&sort=host')
    await expect(rows(page, 'Services').first()).toContainText('Critical')
    await page.getByRole('button', { name: /^View:/ }).click()
    await page.getByLabel('Save what you see as').fill('Broken things')
    await page.getByRole('button', { name: 'Save view' }).click()
    await expect(page.getByRole('button', { name: 'View: Broken things' })).toBeVisible()
    await page.getByRole('button', { name: 'Default', exact: true }).click()
    await expect(page).toHaveURL('/services')
    await page.getByRole('button', { name: 'View: Default' }).click()
    await page.getByRole('button', { name: 'Broken things', exact: true }).click()
    await expect(page).toHaveURL('/services?state=critical&sort=host')
    await page.getByRole('button', { name: /^View:/ }).click()
    await page.getByRole('button', { name: 'Delete the view Broken things' }).click()
    await expect(page.getByRole('button', { name: 'View: Unsaved' })).toBeVisible()
  })

  test('shows a change without reloading', async ({ page }) => {
    const set = (state: string) =>
      sql(`UPDATE check_status SET state = '${state}', output = '${state}: said the test.'
           WHERE service = 'SSH' AND host_id = (SELECT id FROM hosts WHERE name = 'backup-01')`)
    set('OK')
    await page.goto('/services?q=backup-01')
    const row = rows(page, 'Services').filter({ hasText: 'SSH' })
    await expect(row).toContainText('OK')
    await expect(page.getByText('Live', { exact: true })).toBeVisible()
    set('CRITICAL')
    await expect(row).toContainText('CRITICAL: said the test.', { timeout: 10_000 })
    set('OK')
    await expect(row).toContainText('OK: said the test.', { timeout: 10_000 })
  })

  test('shows what a check found again within a minute', async ({ page }) => {
    // The same state as before announces nothing.
    const says = (output: string) =>
      sql(`UPDATE check_status SET output = '${output}'
           WHERE service = 'Ping' AND host_id = (SELECT id FROM hosts WHERE name = 'backup-01')`)
    says('OK: the first answer.')
    await page.clock.install()
    await page.goto('/services?q=backup-01')
    const row = rows(page, 'Services').filter({ hasText: 'Ping' })
    await expect(row).toContainText('OK: the first answer.')
    await expect(page.getByText('Live', { exact: true })).toBeVisible()
    says('OK: the next answer.')
    await page.clock.fastForward(61_000)
    await expect(row).toContainText('OK: the next answer.')
  })

  test('pauses in a hidden tab and catches up', async ({ page }) => {
    let streams = 0
    let loads = 0
    page.on('request', (r) => {
      if (r.url().endsWith('/api/v2/live')) streams++
      if (r.url().includes('/status/services?')) loads++
    })
    const setHidden = (hidden: boolean) =>
      page.evaluate((h) => {
        Object.defineProperty(document, 'hidden', { configurable: true, get: () => h })
        document.dispatchEvent(new Event('visibilitychange'))
      }, hidden)
    await page.goto('/services?q=fs-02')
    await expect(page.getByText('Live', { exact: true })).toBeVisible()
    const closed = page.waitForEvent('requestfailed', (r) => r.url().endsWith('/api/v2/live'))
    await setHidden(true)
    await closed
    const [before, loaded] = [streams, loads]
    await setHidden(false)
    await expect.poll(() => streams).toBe(before + 1)
    await expect.poll(() => loads).toBeGreaterThan(loaded)
  })

  test('says why a list did not load and tries again', async ({ page }) => {
    let broken = false

    await page.route('**/api/v2/status/services*', (route) =>
      broken ? route.fulfill({ status: 500, json: { error: { code: 'internal', message: 'Something broke.' } } }) : route.fallback(),
    )
    await page.goto('/services?q=core')
    await expect(rows(page, 'Services')).toHaveCount(5)
    broken = true
    await page.getByRole('searchbox').fill('core-sw-01')
    await expect(page.getByRole('alert')).toContainText('Something broke.')
    broken = false
    await page.getByRole('button', { name: 'Try again' }).click()
    await expect(rows(page, 'Services')).toHaveCount(2)
  })
})
