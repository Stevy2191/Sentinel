import { proxmox, TOKEN } from './proxmox-server'
import { expect, test } from './test'

test('a cluster is added, and nothing in it twice', async ({ page }) => {
  const pve = await proxmox()
  try {
    await page.goto('/virtualization')
    await expect(page.getByText('No hypervisors yet')).toBeVisible()
    await page.getByRole('link', { name: 'Add a hypervisor' }).click()
    await page.getByRole('textbox', { name: 'Address' }).fill(pve.url)
    await page.getByRole('textbox', { name: 'Token ID' }).fill(TOKEN.id)
    await page.getByRole('textbox', { name: 'Secret' }).fill(TOKEN.secret)
    await page.getByRole('button', { name: 'Connect', exact: true }).click()
    // Nobody vouches for its certificate, so a person compares it.
    await expect(page.getByRole('alert')).toContainText('Is this your Proxmox?')
    await page.getByRole('button', { name: 'It is the same, connect' }).click()
    await expect(page.getByText('✓ Connected')).toBeVisible()
    await expect(page.getByRole('heading', { name: '3. 2 nodes and 5 machines' })).toBeVisible()
    // The demo data has a dc01 with another address.
    await expect(page.getByRole('listitem').filter({ hasText: 'Maybe the same' })).toContainText('1')
    await page.getByRole('button', { name: 'Save', exact: true }).click()

    const machines = page.getByRole('table', { name: 'Machines' })
    await expect(machines.locator('tbody tr')).toHaveCount(5)
    await machines.getByRole('row', { name: 'dc01' }).getByRole('button', { name: 'Is it the same?' }).click()
    const ask = page.getByRole('dialog', { name: 'Is dc01 the host dc01?' })
    await expect(ask).toContainText('Only the name is the same.')
    await ask.getByRole('button', { name: 'Yes, the same' }).click()
    await expect(ask).toBeHidden()
    await expect(machines.getByRole('row', { name: 'dc01' }).getByRole('link', { name: 'dc01' })).toBeVisible()

    await machines.getByRole('row', { name: 'files01' }).getByRole('button', { name: 'Add' }).click()
    const add = page.getByRole('dialog', { name: 'Add files01' })
    await expect(add).toContainText('10.20.1.20')
    await add.getByRole('button', { name: 'Add 1 host' }).click()
    await expect(add).toBeHidden()

    await machines.getByRole('checkbox', { name: 'lab-old' }).check()
    await page.getByRole('button', { name: 'Ignore', exact: true }).click()
    await expect(machines.getByRole('row', { name: 'lab-old' })).toContainText('Ignored')

    // Its page says where it runs.
    await machines.getByRole('link', { name: 'files01' }).click()
    await expect(page.getByRole('heading', { name: 'files01', level: 1 })).toBeVisible()
    await expect(page.getByRole('link', { name: 'pve-01' }).first()).toBeVisible()
    await expect(page.getByText('It starts on another node')).toBeVisible()

    await page.goto('/virtualization')
    const nodes = page.getByRole('table', { name: 'Nodes of lab' })
    await expect(nodes.getByRole('row', { name: 'pve-01' })).toContainText('2 of 2 running')
    await expect(page.getByRole('table', { name: 'Storage of lab' })).toContainText('backup-nas')
    await nodes.getByRole('link', { name: 'pve-02' }).click()
    await expect(page.getByText('What runs on this node')).toBeVisible()
    await expect(page.getByText('dns01')).toBeVisible()
  } finally {
    pve.stop()
  }
})
