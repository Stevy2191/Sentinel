import { expect, test } from './test'

test('everything on the ports of a switch, also what does not say who it is', async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 860 })
  await page.goto('/hosts?q=core-sw-02')
  await page.getByRole('link', { name: 'core-sw-02', exact: true }).first().click()
  await page.getByRole('tab', { name: /^Neighbors/ }).click()
  await page.getByRole('button', { name: 'All devices 24' }).click()
  const all = page.getByRole('table', { name: 'All devices' })
  const rows = all.locator('tbody tr')
  await expect(rows).toHaveCount(24)
  await expect(rows.first()).toContainText(/0\/1print-hq-02\.example\.org10\.20\.30\.31Hewlett Packard/)
  await expect(all.getByRole('row', { name: /laptop-14/ })).toContainText('Through ap-hq-12')
  await expect(all.getByRole('row', { name: /10\.20\.30\.12/ })).toContainText('0/3ap-hq-12')
  await expect(all.getByRole('row', { name: /pc-shop-03/ })).toContainText('1 of 11 on this port')
  await expect(all.getByRole('row', { name: /10\.20\.70\.9/ })).toContainText('Not seen by a switch')
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/all-devices.png` })

  await all.getByRole('checkbox', { name: 'Select print-hq-02.example.org' }).check()
  await all.getByRole('checkbox', { name: 'Select PC-PAYROLL-2' }).check()
  await page.getByRole('button', { name: 'Add 2 hosts' }).click()
  await expect(page.getByRole('dialog').getByRole('textbox', { name: /name/i }).first()).toHaveValue('print-hq-02.example.org')
  await page.keyboard.press('Escape')
  await expect(page.getByRole('dialog')).toBeHidden()

  // A MAC address in any way of writing it.
  await page.getByRole('searchbox', { name: 'Name, address, MAC, maker or port' }).fill('0009.dc10.2006')
  await expect(rows).toHaveCount(1)
  await page.getByRole('link', { name: 'Add host 10.20.30.36' }).click()
  await expect(page.getByLabel('Address or DNS name')).toHaveValue('10.20.30.36')
  // Back finds what was searched for.
  await page.goBack()
  await expect(rows).toHaveCount(1)
  await page.getByRole('button', { name: /^Neighbors/ }).click()
  await expect(page.getByRole('table', { name: 'Neighbors' })).toBeVisible()
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/neighbors.png` })
})
