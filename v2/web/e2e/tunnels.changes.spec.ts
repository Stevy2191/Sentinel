import { expect, test } from './test'

const shot = (page: import('@playwright/test').Page, name: string) => (process.env.SHOTS ? page.screenshot({ path: `${process.env.SHOTS}/${name}.png` }) : undefined)

test('the VPN tunnels of a firewall, and who is told when one goes down', async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 860 })
  await page.goto('/hosts?q=fw-hq-01')
  await page.getByRole('table', { name: 'Hosts' }).getByRole('link', { name: 'fw-hq-01', exact: true }).click()
  await page.getByRole('tab', { name: /VPN tunnels 1 in trouble/ }).click()
  const row = (name: string) => page.getByRole('table', { name: 'VPN tunnels' }).getByRole('row').filter({ hasText: name })
  await expect(row('shop-vpn')).toContainText(/Up.*10\.20\.70\.0\/24.*42 Mb\/s/)
  await expect(row('shop-vpn').getByRole('img')).toHaveAccessibleName(/up to \d+/)
  await expect(row('annex-vpn')).toContainText(/✕.*annex-dist-01/)
  // Nobody watches the backup, so it is no alarm that it is down.
  await expect(row('dc-backup')).not.toContainText('✕')
  await shot(page, 'tunnels')

  await row('dc-backup').getByRole('button', { name: 'Alerts for dc-backup' }).click()
  await expect(row('dc-backup')).toContainText('✕')
  await expect(page.getByRole('tab', { name: /VPN tunnels 2 in trouble/ })).toBeVisible()
  await row('dc-backup').getByRole('button', { name: 'Alerts for dc-backup' }).click()
  await expect(row('dc-backup')).not.toContainText('✕')

  await row('shop-vpn').getByRole('link', { name: 'shop-vpn' }).click()
  await expect(page.getByRole('heading', { name: 'VPN tunnel shop-vpn' })).toBeVisible()
  await expect(page.getByRole('main')).toContainText('In through the tunnel')
  await shot(page, 'tunnel-service')
})
