import { expect, test } from './test'

const shot = (page: import('@playwright/test').Page, name: string) => (process.env.SHOTS ? page.screenshot({ path: `${process.env.SHOTS}/${name}.png` }) : undefined)

test('what a Cisco switch measures itself, and what its QoS classes drop', async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 860 })
  await page.goto('/hosts?q=core-sw-01')
  await page.getByRole('table', { name: 'Hosts' }).getByRole('link', { name: 'core-sw-01', exact: true }).click()
  await page.getByRole('tab', { name: /IP SLA 1 in trouble/ }).click()
  const row = (table: string, name: string) => page.getByRole('table', { name: table }).getByRole('row').filter({ hasText: name })
  await expect(row('IP SLA operations', 'cloud-calls')).toContainText(/OK.*UDP jitter, every 60 s.*203\.0\.113\.60.*24\.6 ms.*1\.8 ms.*0\.4%.*4\.3/)
  await expect(row('IP SLA operations', 'annex-gateway')).toContainText(/✕.*No answer in time/)
  await expect(row('IP SLA operations', 'Operation 90')).toContainText('Not running')
  await shot(page, 'ip-sla')
  await row('IP SLA operations', 'annex-voice').getByRole('button', { name: 'Alerts for annex-voice' }).click()
  await expect(page.getByRole('tab', { name: /IP SLA \d+ in trouble/ })).toBeVisible()
  await expect(row('IP SLA operations', 'annex-voice').getByRole('link', { name: 'annex-voice' })).toBeVisible()
  await row('IP SLA operations', 'annex-voice').getByRole('button', { name: 'Alerts for annex-voice' }).click()

  await page.getByRole('tab', { name: /^QoS/ }).click()
  const classes = page.getByRole('table', { name: 'QoS classes' })
  await expect(classes.locator('tbody tr')).toHaveCount(9)
  await expect(row('QoS classes', '640 Mb/s')).toContainText(/0\/2.*Out.*class-default.*▲ 7\.4%/)
  await shot(page, 'qos')
  await page.getByLabel('Only what drops traffic now (2)').check()
  await expect(classes.locator('tbody tr')).toHaveCount(2)
  await page.setViewportSize({ width: 390, height: 844 })
  await shot(page, 'qos-phone')
})
