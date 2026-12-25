import { sql } from './seed'
import { expect, test } from './test'

test('found parents are checked, and Sentinel is told where it is', async ({ page }) => {
  sql(`
    INSERT INTO hosts (folder_id, name, address, kind) SELECT 1, 'found-sw-0' || n, ('10.20.94.' || n)::inet, 'network' FROM generate_series(1, 2) n;
    INSERT INTO hosts (folder_id, name, address) SELECT 1, 'found-srv-0' || n, ('10.20.95.' || n)::inet FROM generate_series(1, 4) n;
    INSERT INTO links (a_host_id, b_host_id, basis, sources, first_seen, last_seen)
    SELECT a.id, b.id, v.basis, ARRAY[v.source], now(), now()
    FROM (VALUES ('found-sw-01', 'found-sw-02', 'both_ends', 'lldp'), ('found-sw-01', 'found-srv-01', 'one_end', 'lldp'),
                 ('found-sw-02', 'found-srv-02', 'worked_out', 'mac_table'), ('found-sw-02', 'found-srv-03', 'worked_out', 'mac_table'),
                 ('found-sw-02', 'found-srv-04', 'worked_out', 'mac_table')) v (a, b, basis, source)
    JOIN hosts a ON a.name = v.a JOIN hosts b ON b.name = v.b;`)
  await page.goto('/admin/system')
  await expect(page.getByText('Not known, so Sentinel cannot fill in')).toBeVisible()
  await page.getByRole('button', { name: 'Choose' }).click()
  const dialog = page.getByRole('dialog')
  await dialog.getByLabel('Find a host').fill('found-sw-01')
  await dialog.getByRole('button', { name: 'found-sw-01' }).click()
  await dialog.getByRole('button', { name: 'Save' }).click()
  await expect(dialog).toBeHidden()
  await expect(page.getByRole('link', { name: 'found-sw-01' })).toBeVisible()

  await page.goto('/hosts')
  await expect(page.getByText('Sentinel found what 4 hosts are reached through')).toBeVisible()
  await page.getByRole('link', { name: 'Check', exact: true }).click()
  const table = page.getByRole('table', { name: 'Found parents' })
  await expect(table.getByRole('row', { name: /found-srv-01/ })).toContainText('Only one of the two reports the link')
  await page.getByRole('button', { name: 'found-srv-01 is reached through found-sw-01' }).click()
  await page.getByRole('button', { name: 'found-srv-02 is not reached through found-sw-02' }).click()
  await expect(table.getByRole('row')).toHaveCount(3)
  await page.getByRole('button', { name: 'Accept all 2' }).click()
  await expect(page.getByText('Nothing to check')).toBeVisible()

  await page.goto('/hosts?q=found-srv-01')
  await page.getByRole('link', { name: 'found-srv-01' }).click()
  await expect(page.getByText('Found by Sentinel')).toBeVisible()
})
