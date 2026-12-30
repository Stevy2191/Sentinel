import { expect, test } from './test'

// Last: other tests need the outage this one plans away.
test('a host in downtime leaves the counts and the overview calm', async ({ page }) => {
  await page.goto('/')
  const site = page.getByLabel('Site', { exact: true })
  await site.selectOption({ label: 'Site: Annex' })
  const top = page.getByRole('heading', { level: 1 })
  await expect(top).toHaveText(/3 hosts are not up/)
  const counts = page.getByRole('banner').getByRole('link', { name: /^Open problems/ })
  await expect(counts).toContainText('disaster')

  await page.goto('/hosts?q=annex-dist-01')
  await page.getByRole('table', { name: 'Hosts' }).getByRole('link', { name: 'annex-dist-01', exact: true }).click()
  await page.getByRole('button', { name: 'More', exact: true }).click()
  await page.getByRole('button', { name: 'Plan downtime…' }).click()
  const form = page.getByRole('dialog', { name: 'Schedule downtime' })
  await form.getByLabel('Reason').fill('Switch swap')
  await form.getByRole('button', { name: 'Save' }).click()
  await expect(form).toBeHidden()

  await page.getByRole('link', { name: 'Overview', exact: true }).click()
  await site.selectOption({ label: 'Site: Annex' })
  await expect(top).toHaveText(/All good, 1 host in planned downtime/)
  await expect(counts).not.toContainText('disaster')
  await page.getByRole('region', { name: 'In short' }).getByRole('link', { name: '1 in downtime' }).click()
  await page.getByRole('button', { name: 'Switch swap' }).click()

  // The lists still have it, and say that it is planned.
  await page.goto('/hosts?q=annex-dist-01')
  const row = page.getByRole('table', { name: 'Hosts' }).getByRole('row', { name: /annex-dist-01/ })
  await expect(row).toContainText('Down')
  await expect(row.getByRole('link', { name: 'Planned' })).toBeVisible()
  await page.goto('/services?q=annex-dist-01')
  await expect(page.getByRole('table', { name: 'Services' }).getByRole('link', { name: 'Planned' })).toHaveCount(2)
  await page.goto('/problems?q=annex-dist-01')
  await expect(page.getByText('In downtime until').first()).toBeVisible()

  await page.goto('/downtimes')
  await page.getByRole('button', { name: 'Switch swap' }).click()
  await page.getByRole('dialog', { name: 'Switch swap' }).getByRole('button', { name: 'End now' }).click()
  await page.getByRole('dialog', { name: 'End this downtime now?' }).getByRole('button', { name: 'End it now' }).click()
  await expect(page.getByRole('button', { name: 'Switch swap' })).toBeHidden()
  await page.goto('/')
  await expect(counts).toContainText('disaster')
})
