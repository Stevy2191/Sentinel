import { sql } from './seed'
import { expect, test } from './test'

test('hosts that are down for long are kept or removed', async ({ page }) => {
  sql(`
    INSERT INTO hosts (folder_id, name, address, created_at)
    SELECT 1, 'old-sw-0' || n, ('10.20.4.' || n)::inet, now() - interval '700 days' FROM generate_series(1, 3) n;
    INSERT INTO check_status (host_id, service, state, state_type, output, last_check, status)
    SELECT id, '', s.state, 'hard', 'No replies.', now(), jsonb_build_object('last_change', extract(epoch FROM now() - interval '40 days')::bigint)
    FROM hosts, (VALUES ('UP')) s (state) WHERE name LIKE 'old-sw-0%';
    UPDATE check_status SET state = 'DOWN' WHERE host_id IN (SELECT id FROM hosts WHERE name LIKE 'old-sw-0%');`)
  await page.goto('/hosts')
  await expect(page.getByText('3 hosts have been down for 30 days or longer.')).toBeVisible()
  await page.getByRole('link', { name: 'Still in use?' }).click()
  const table = page.getByRole('table', { name: 'Retired hosts' })
  await expect(table.getByRole('row', { name: /old-sw-01/ })).toContainText('21 mo')

  await page.getByRole('button', { name: 'Change the 30 days' }).click()
  const dialog = page.getByRole('dialog')
  await dialog.getByLabel('Days down').fill('35')
  await dialog.getByRole('button', { name: 'Save' }).click()
  await expect(dialog).toBeHidden()
  await expect(page.getByText('Down for 35 days or longer')).toBeVisible()

  await page.getByRole('button', { name: 'Keep old-sw-01' }).click()
  await expect(table.getByRole('row')).toHaveCount(3)
  await table.getByRole('checkbox', { name: 'Select old-sw-02' }).check()
  await table.getByRole('checkbox', { name: 'Select old-sw-03' }).check()
  await page.getByRole('button', { name: 'Remove 2…' }).click()
  await expect(dialog).toContainText('Remove 2 hosts?')
  await dialog.getByRole('button', { name: 'Remove' }).click()
  await expect(dialog).toBeHidden()
  await expect(page.getByText('No host has been down that long')).toBeVisible()
  await page.goto('/hosts?q=old-sw')
  await expect(page.getByRole('table', { name: 'Hosts' }).getByRole('link', { name: 'old-sw-01' })).toBeVisible()
  await expect(page.getByRole('link', { name: 'old-sw-02' })).toHaveCount(0)
})
