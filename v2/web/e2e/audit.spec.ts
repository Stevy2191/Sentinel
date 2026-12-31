import { expect, test } from './test'

test('the audit log is searched, opened, checked and exported', async ({ page }) => {
  await page.goto('/admin/audit')
  const table = page.getByRole('table', { name: 'Audit log' })
  await expect(table.getByRole('row').nth(1)).toBeVisible()

  await page.getByLabel('About').selectOption({ label: 'About: Hosts and services' })
  await page.getByRole('searchbox', { name: 'Who, what, object, IP' }).fill('core-sw-01')
  await expect(page).toHaveURL(/kind=hosts&q=core-sw-01|q=core-sw-01&kind=hosts/)
  await table.getByRole('row', { name: /Added host core-sw-01/ }).getByRole('button', { name: 'Added host' }).click()
  const dialog = page.getByRole('dialog')
  await expect(dialog.getByRole('table', { name: 'What changed' }).getByRole('row', { name: /^name nothing core-sw-01/ })).toBeVisible()
  await dialog.getByRole('button', { name: 'Close' }).click()

  await page.getByRole('searchbox', { name: 'Who, what, object, IP' }).fill('no such thing')
  await expect(page.getByRole('heading', { name: 'Nothing matches' })).toBeVisible()
  await page.getByRole('button', { name: 'Clear the filters' }).click()
  await expect(table.getByRole('row').nth(1)).toBeVisible()

  // Sorted by a heading, the oldest first, then the usual order again.
  const when = table.getByRole('columnheader', { name: 'When' })
  await when.getByRole('button').click()
  await expect(when).toHaveAttribute('aria-sort', 'ascending')
  await expect(page).toHaveURL(/sort=at/)
  await expect(table.getByRole('row').nth(1)).toBeVisible()
  await when.getByRole('button').click()
  await expect(when).toHaveAttribute('aria-sort', 'descending')
  await when.getByRole('button').click()
  await expect(page).not.toHaveURL(/sort=/)

  // No raw keys, ids or codes in the table.
  await page.getByLabel('About').selectOption({ label: 'About: Folders, rules and tags' })
  await expect(table.getByRole('row', { name: /Added folder setting Time zone on All hosts America\/Chicago/ }).first()).toBeVisible()
  await page.getByLabel('About').selectOption({ label: 'About: everything' })
  await expect(table.getByText(/redacted|_id|\bid:/)).toHaveCount(0)

  await page.getByRole('button', { name: 'Check the log' }).click()
  await expect(dialog.getByText('The log is intact.')).toBeVisible()
  await dialog.getByRole('button', { name: 'Close' }).click()

  const download = page.waitForEvent('download')
  await page.getByRole('link', { name: 'Export CSV' }).click()
  expect((await download).suggestedFilename()).toBe('audit-log.csv')
})

test('the audit log fits its box, however narrow', async ({ page }) => {
  const long = 'x'.repeat(300)
  await page.route('**/api/v2/audit?*', (route) =>
    route.fulfill({
      json: [
        {
          seq: 2, at: '2026-12-01T10:00:00Z', actor_kind: 'user', actor: 'alex', action: 'host.update', outcome: 'denied',
          target_type: 'host', target_name: 'a-host-with-a-very-long-name.building-7.annex.example.org',
          source_ip: '2001:0db8:85a3:0000:0000:8a2e:0370:7334', detail: {}, diff: [{ path: 'notes', before: null, after: long }],
        },
      ],
    }),
  )
  await page.goto('/admin/audit')
  const table = page.getByRole('table', { name: 'Audit log' })
  for (const width of [1920, 1512, 1280, 1024, 768, 390]) {
    await page.setViewportSize({ width, height: 850 })
    await expect(table.getByText('2001:0db8:85a3:0000:0000:8a2e:0370:7334').filter({ visible: true })).toBeInViewport({ ratio: 1 })
    expect(await table.evaluate((t) => t.scrollWidth - (t.parentElement?.clientWidth ?? 0)), `${width} wide`).toBeLessThanOrEqual(0)
  }
  // The whole entry fits too.
  await table.getByRole('button', { name: 'Changed host' }).click()
  const changed = page.getByRole('dialog').getByRole('table', { name: 'What changed' })
  await expect(changed.getByText(long)).toBeVisible()
  expect(await changed.evaluate((t) => t.scrollWidth - (t.parentElement?.clientWidth ?? 0))).toBeLessThanOrEqual(0)
})
