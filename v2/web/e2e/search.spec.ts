import { expect, test } from './test'

test('search opens with "/" and goes to hosts, services, folders, pages and help', async ({ page }) => {
  await page.goto('/')
  await expect(page.getByRole('heading', { name: /not up/, level: 1 })).toBeVisible()
  await page.keyboard.press('/')
  const box = page.getByRole('combobox', { name: 'Search for' })
  const option = page.getByRole('option')
  await expect(box).toBeFocused()

  await box.fill('10.20.0.2')
  await expect(option.first()).toContainText('core-sw-01')
  await expect(option.first()).toContainText('UP')
  await box.press('Enter')
  await expect(page.getByRole('heading', { name: 'core-sw-01', level: 1 })).toBeVisible()
  await page.getByRole('link', { name: 'HQ', exact: true }).click()
  await expect(page).toHaveURL(/\/hosts\?folder_id=\d+$/)

  await page.keyboard.press('Control+k')
  await box.fill('annex')
  await expect(option.filter({ hasText: /^annex-dist-01/ }).first()).toBeVisible()
  await option.filter({ hasText: /^Annex Site$/ }).click()
  await expect(page).toHaveURL(/\/hosts\?folder_id=\d+$/)

  await page.getByRole('button', { name: 'Search', exact: true }).click()
  await box.fill('audit')
  await expect(option.first()).toContainText('Audit log')
  await box.fill('puase a host')
  await expect(option.filter({ hasText: 'Hosts' }).first()).toBeVisible()
  await box.fill('zzzz')
  await expect(page.getByText('Nothing found for “zzzz”.')).toBeVisible()
  await box.press('Escape')
  await expect(box).toBeHidden()

  // Typing a slash in a field is just that.
  await page.getByRole('searchbox').fill('')
  await page.getByRole('searchbox').press('/')
  await expect(box).toBeHidden()
})

test('the overview shows what is wrong and leads there', async ({ page }) => {
  await page.setViewportSize({ width: 1200, height: 750 })
  await page.goto('/')
  await expect(page.getByRole('heading', { level: 1 })).toHaveText(/hosts? (is|are) not up, \d+ services? (is|are) in trouble$/)
  // The demo has one user and no way to send: two of four steps are done.
  const start = page.getByRole('region', { name: 'Getting started' })
  await expect(start).toContainText('of 4 done')
  const active = page.getByRole('region', { name: 'Active problems' })
  await expect(active.getByRole('listitem').first()).toContainText('Disaster')
  // Acknowledged: somebody is on it.
  await expect(active).not.toContainText('Certificate')
  await expect(page.getByRole('list', { name: 'Open problems over time' }).getByRole('listitem')).toHaveCount(24)
  // People were told of the worst ones.
  await expect(page.getByRole('list', { name: 'Open problems over time' })).toContainText(/\d+ alerts? sent/)
  await expect(page.getByRole('table', { name: 'Noisiest checks' }).getByRole('row').nth(1)).toContainText('core-sw-01: SSH')
  await expect(page.getByRole('table', { name: 'Availability' })).toContainText('Network')
  // The recurring one once, with its next time.
  const planned = page.getByRole('region', { name: 'Planned downtime' })
  await expect(planned.getByRole('listitem').first()).toContainText(/Now.*Printer firmware/)
  await expect(planned.getByRole('button', { name: 'Nightly backups' })).toHaveCount(1)
  await planned.getByRole('button', { name: 'UPS battery swap' }).click()
  await page.getByRole('dialog', { name: 'UPS battery swap' }).getByRole('button', { name: 'Close', exact: true }).last().click()
  const fixed = page.getByRole('region', { name: 'Recently fixed' })
  await expect(fixed.getByRole('listitem').filter({ hasText: 'core-sw-01: SSH' }).first()).toContainText(/Replaced the fan tray.*lasted 7 min/)
  expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0)
  await page.getByRole('button', { name: '30 d' }).click()
  await expect(page.getByRole('list', { name: 'Open problems over time' }).getByRole('listitem')).toHaveCount(30)

  // One site only, kept in the address.
  await page.getByLabel('Site', { exact: true }).selectOption({ label: 'Site: Data center' })
  await expect(active.getByRole('listitem')).toHaveCount(1)
  await expect(page.getByRole('heading', { level: 1 })).toContainText('All hosts are up, 1 service is in trouble')
  await expect(planned).not.toContainText('Printer firmware')
  await page.reload()
  await active.getByRole('link', { name: 'sql-01: SQL', exact: true }).click()
  await expect(page.getByRole('heading', { name: 'sql-01: SQL', level: 1 })).toBeVisible()

  await page.goto('/')
  await page.getByRole('link', { name: '9 not OK' }).click()
  await expect(page).toHaveURL('/services?state=critical,warning,unknown')

  await page.goto('/')
  await start.getByRole('button', { name: 'Hide' }).click()
  await expect(start).toBeHidden()
  await page.reload()
  await expect(active).toBeVisible()
  await expect(start).toBeHidden()
})

test('Enter opens a host that was found while services are still being looked for', async ({ page }) => {
  await page.goto('/')
  await expect(page.getByRole('heading', { name: /not up/, level: 1 })).toBeVisible()
  await page.route('**/status/services?q=*', async (route) => {
    await new Promise((done) => setTimeout(done, 3_000))
    await route.continue().catch(() => undefined)
  })
  await page.keyboard.press('/')
  const box = page.getByRole('combobox', { name: 'Search for' })
  await box.fill('10.20.0.2')
  await expect(page.getByRole('option').first()).toContainText('core-sw-01')
  await box.press('Enter')
  await expect(page).toHaveURL(/\/hosts\/\d+$/, { timeout: 2_000 })
})
