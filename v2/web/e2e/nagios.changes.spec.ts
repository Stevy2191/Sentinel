import { expect, test } from './test'

const CONFIG = `
define command {
  command_name check_ping
  command_line /usr/lib/nagios/plugins/check_ping -H $HOSTADDRESS$ -w $ARG1$ -c $ARG2$
}
define command {
  command_name check_ssh
  command_line /usr/lib/nagios/plugins/check_ssh $HOSTADDRESS$
}
define command {
  command_name check_nrpe
  command_line /usr/lib/nagios/plugins/check_nrpe -H $HOSTADDRESS$ -c $ARG1$
}
define host {
  host_name moved-sw-01
  alias Switch from Nagios
  address 10.20.77.1
  check_command check_ping!100,20%!500,60%
  hostgroups moved-network
}
define host {
  host_name moved-web-01
  address 10.20.77.2
  check_command check_ping!100,20%!500,60%
  parents moved-sw-01
}
define host {
  host_name localhost
  address 127.0.0.1
}
define hostgroup {
  hostgroup_name moved-network
  alias Switches
}
define service {
  host_name moved-web-01
  service_description SSH
  check_command check_ssh
}
define service {
  host_name moved-web-01
  service_description Load
  check_command check_nrpe!check_load
}
define contact {
  contact_name nobody-here
  email nobody@example.org
}
this line is not Nagios
`

test('hosts and checks come over from Nagios after a look', async ({ page }) => {
  await page.goto('/config/hosts/new')
  await page.getByRole('link', { name: 'Import its hosts and checks' }).click()
  await expect(page.getByRole('heading', { name: 'Nagios import' })).toBeVisible()
  await expect(page.getByRole('button', { name: 'Import…' })).toBeHidden()
  await page.locator('input[type=file]').setInputFiles({ name: 'objects.cache', mimeType: 'text/plain', buffer: Buffer.from(CONFIG) })

  const totals = page.getByRole('region', { name: 'Hosts', exact: true })
  await expect(totals).toContainText('new2')
  const hosts = page.getByRole('table', { name: 'Hosts' })
  await expect(hosts.getByRole('row', { name: /localhost/ })).toContainText('Left out')
  await hosts.getByRole('button', { name: 'moved-web-01' }).click()
  const checks = page.getByRole('table', { name: 'Checks of moved-web-01' })
  await expect(checks.getByRole('row', { name: /SSH/ })).toContainText('New')
  await expect(checks.getByRole('row', { name: /Load/ })).toContainText('Comes with the server agent')
  await expect(page.getByText('Reached through moved-sw-01')).toBeVisible()
  await page.screenshot({ path: 'test-results/nagios-hosts.png', fullPage: true })

  // Choices show at once.
  await page.getByRole('tab', { name: /Commands/ }).click()
  await page.getByLabel('What to do with check_nrpe').selectOption({ label: 'Push check instead' })
  await expect(page.getByRole('row', { name: /check_nrpe/ })).toContainText('1 of 1')
  await page.screenshot({ path: 'test-results/nagios-commands.png', fullPage: true })
  await page.getByRole('tab', { name: /Host groups/ }).click()
  await page.getByLabel('Folder for moved-network').selectOption({ index: 2 })
  await page.getByRole('tab', { name: /People/ }).click()
  await expect(page.getByLabel('Account of nobody-here')).toHaveValue('')
  await page.getByRole('tab', { name: /Not read/ }).click()
  await expect(page.getByRole('table', { name: 'Not read' })).toContainText('objects.cache')

  await page.getByRole('button', { name: 'Import…' }).click()
  const dialog = page.getByRole('dialog')
  await expect(dialog).toContainText('2 new hosts and 2 new checks')
  await dialog.getByRole('button', { name: 'Import', exact: true }).click()
  // The whole page, so that a failure prints why it was refused.
  await expect(page.locator('body')).toContainText('Load on moved-web-01')
  await page.getByRole('link', { name: 'Open Hosts' }).click()
  await page.goto('/hosts?q=moved-')
  await expect(page.getByRole('link', { name: 'moved-web-01' })).toBeVisible()
  await expect(page.getByRole('link', { name: 'moved-sw-01' })).toBeVisible()

  // A second time there is nothing left to do.
  await page.goto('/config/nagios')
  await page.locator('input[type=file]').setInputFiles({ name: 'objects.cache', mimeType: 'text/plain', buffer: Buffer.from(CONFIG) })
  await expect(page.getByRole('region', { name: 'Hosts', exact: true })).toContainText('already here2')
})

test('the log of Nagios lies beside what Sentinel found', async ({ page }) => {
  await page.goto('/config/nagios')
  await page.getByRole('link', { name: 'Side by side' }).click()
  await expect(page.getByRole('heading', { name: 'Nagios side by side' })).toBeVisible()
  const start = Math.floor(Date.now() / 1000)
  await page.route('**/api/v2/nagios/compare', (r) => {
    const side = { from: start - 7200, to: start - 3600, state: 'CRITICAL', output: 'connection refused', told: true, downtime: false }
    const row = { host_id: 1, host: 'web-01', service_id: 2, service: 'SSH', problem_id: null }
    return r.fulfill({
      json: {
        covered: [{ from: start - 86_400, to: start }],
        compared: 12,
        both: 1,
        only_nagios: 1,
        only_sentinel: 0,
        rows: [
          { ...row, found_by: 'nagios', nagios: side, sentinel: null },
          { ...row, found_by: 'both', nagios: side, sentinel: { ...side, from: side.from - 120, state: 'high' }, problem_id: 3 },
        ],
        missing: [{ host: 'old-01', service: null, outages: 2 }],
        not_logs: [],
      },
    })
  })
  await page.locator('input[type=file]').setInputFiles({ name: 'nagios.log', mimeType: 'text/plain', buffer: Buffer.from(`[${start}] HOST ALERT: web-01;DOWN;HARD;1;lost`) })
  const outages = page.getByRole('table', { name: 'Outages' })
  await expect(outages.getByRole('row')).toHaveCount(2)
  await expect(outages).toContainText('connection refused')
  await expect(page.getByRole('table', { name: 'Only in Nagios' })).toContainText('old-01')
  await page.screenshot({ path: 'test-results/nagios-compare.png', fullPage: true })
  await page.getByLabel('Found by', { exact: true }).selectOption('Both')
  await expect(outages).toContainText('Sentinel was 2 min earlier')

  // The server itself, with a log of nothing it knows.
  await page.unroute('**/api/v2/nagios/compare')
  await page.locator('input[type=file]').setInputFiles({ name: 'notes.txt', mimeType: 'text/plain', buffer: Buffer.from('hello') })
  await expect(page.getByText('Not a Nagios log: notes.txt')).toBeVisible()
})
