import { mkdirSync, rmSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import type { Page } from '@playwright/test'
import { sql } from './seed'
import { expect, test } from './test'

/** Some messages go by themselves meanwhile. */
async function clearMessages(page: Page) {
  await expect(async () => {
    const messages = page.getByRole('button', { name: 'Dismiss' })
    if (await messages.count()) await messages.first().click({ timeout: 500 })
    await expect(messages).toHaveCount(0, { timeout: 100 })
  }).toPass({ timeout: 10_000 })
}

test('a server is added with the agent, and chosen what to watch', async ({ page }) => {
  // It goes through all pages of a server, longer than the 20 seconds of one test.
  test.slow()
  await page.goto('/hosts')
  await page.getByRole('link', { name: 'Add host' }).click()
  await page.getByRole('list', { name: 'What to monitor' }).getByRole('link', { name: /^Server/ }).click()
  await expect(page.getByRole('heading', { level: 1, name: 'Add a server' })).toBeVisible()
  await page.getByLabel('Folder').selectOption({ label: 'HQ' })
  await page.getByRole('button', { name: 'Show the command' }).click()
  await expect(page.getByText(/^curl -fsS http\S+\/install\.sh \| sudo sh -s -- --token snta_\S+$/)).toBeVisible()
  await page.getByRole('button', { name: 'Without sudo' }).click()
  await expect(page.getByText(/^curl -fsS http\S+\/install\.sh \| sh -s -- --token snta_\S+$/)).toBeVisible()
  await page.getByText('It says that curl is not found?').click()
  await expect(page.getByText(/^wget -qO- http\S+\/install\.sh \| sh -s -- --token snta_\S+$/)).toBeVisible()
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/sudo.png` })
  await page.getByRole('tab', { name: 'Windows' }).click()
  await expect(page.getByText(/\(irm http\S+\/install\.ps1\)\)\) -Token snta_\S+$/)).toBeVisible()
  await expect(page.getByText('Works once, for 24 hours')).toBeVisible()
  await expect(page.getByText('Run the command on the server.')).toBeVisible()

  // The server arrives, and its first report a little later. The token is
  // the one of this page: the next test makes one for a host.
  sql(`
    WITH h AS (INSERT INTO hosts (folder_id, name, address, check_mode) SELECT folder_id, 'app-01', '10.20.4.11', 'agent' FROM agent_tokens WHERE host_id IS NULL ORDER BY id DESC LIMIT 1 RETURNING id)
    INSERT INTO agents (public_key, state, host_id, version, hostname, os, os_name, kernel, arch, address, token_id)
    SELECT decode(repeat('a1', 32), 'hex'), 'trusted', h.id, '2.0.0', 'app-01', 'linux', 'Debian GNU/Linux 13 (trixie)', '6.12', 'x86_64', '10.20.4.11', (SELECT max(id) FROM agent_tokens WHERE host_id IS NULL) FROM h;`)
  await expect(page.getByRole('status').getByRole('link', { name: 'app-01' })).toBeVisible()
  await expect(page.getByText('Its first full report is on the way.')).toBeVisible()
  sql(`
    INSERT INTO services (host_id, name, kind, params) SELECT h.id, v.name, 'agent', v.params::jsonb FROM hosts h,
      (VALUES ('Agent reports', '{"part": "answers"}'), ('CPU', '{"part": "health", "metric": "cpu", "instance": ""}'), ('Memory', '{"part": "health", "metric": "memory", "instance": ""}')) v (name, params) WHERE h.name = 'app-01';
    INSERT INTO device_offers (host_id, kind, metric, name, recommend, first_seen) SELECT h.id, 'agent', v.metric, v.name, v.recommend, now() FROM hosts h,
      (VALUES ('cpu', 'CPU', 'watch'), ('memory', 'Memory', 'watch'), ('swap', 'Swap', 'offer')) v (metric, name, recommend) WHERE h.name = 'app-01';
    INSERT INTO device_values (host_id, metric, kind, unit, value, at) SELECT id, 'swap', 'gauge', '%', 12, now() FROM hosts WHERE name = 'app-01';`)
  const watch = page.getByRole('region', { name: 'What should Sentinel watch on app-01?' })
  await expect(watch.getByRole('checkbox', { name: 'CPU' })).toBeChecked()
  await watch.getByRole('checkbox', { name: 'Memory' }).uncheck()
  await watch.getByText('More: CPU, memory and storage').click()
  await expect(watch.getByText('12%')).toBeVisible()
  await watch.getByRole('checkbox', { name: 'Swap' }).check()
  await watch.getByRole('button', { name: 'Save' }).click()
  await expect(page.getByRole('heading', { level: 1, name: 'app-01' })).toBeVisible()
  await page.getByRole('tab', { name: /^Services/ }).click()
  const services = page.getByRole('table', { name: 'Services' })
  await expect(services.getByRole('link', { name: 'Swap', exact: true })).toBeVisible()
  await expect(services.getByRole('link', { name: 'Memory', exact: true })).toHaveCount(0)

  // Its page: only what the agent said.
  sql(`
    INSERT INTO services (host_id, name, kind, params) SELECT id, 'Storage /var', 'agent', '{"part": "health", "metric": "storage_pct", "instance": "/var"}'::jsonb FROM hosts WHERE name = 'app-01';
    INSERT INTO device_offers (host_id, kind, metric, instance, name, recommend, first_seen) SELECT id, 'agent', 'storage_pct', '/var', 'Storage /var', 'watch', now() FROM hosts WHERE name = 'app-01';
    INSERT INTO device_values (host_id, metric, instance, kind, unit, value, high, at) SELECT h.id, v.metric, v.instance, 'gauge', v.unit, v.value, v.value, now() FROM hosts h,
      (VALUES ('cpu_pct', '', '%', 27.0), ('load_5', '', '', 1.1), ('memory_pct', '', '%', 64), ('memory_used', '', 'B', 10e9), ('memory_total', '', 'B', 16e9), ('swap_pct', '', '%', 0),
        ('uptime', '', 's', 3715200), ('signed_in_users', '', '', 2), ('agent_cpu', '', '%', 0.3), ('agent_memory', '', 'B', 19e6), ('agent_waiting', '', '', 0), ('clock_difference', '', 's', 0.04),
        ('storage_pct', '/', '%', 35), ('storage_used', '/', 'B', 21e9), ('storage_total', '/', 'B', 60e9), ('storage_pct', '/var', '%', 91), ('storage_used', '/var', 'B', 182e9), ('storage_total', '/var', 'B', 200e9),
        ('network_in', 'eno1', 'bps', 12.1e6), ('network_out', 'eno1', 'bps', 3e6)) v (metric, instance, unit, value)
      WHERE h.name = 'app-01';
    INSERT INTO device_values (host_id, metric, instance, kind, unit, text, at) SELECT h.id, 'service_state', v.instance, 'gauge', '', v.text, now() FROM hosts h,
      (VALUES ('cron', 'running'), ('backup-sync', 'failed, exit code 1'), ('docker', 'running'), ('nginx', 'running'), ('postgresql', 'running'), ('ssh', 'running'), ('chrony', 'running'), ('dbus', 'running'), ('polkit', 'running'), ('rsyslog', 'running'), ('smartd', 'running')) v (instance, text)
      WHERE h.name = 'app-01';
    INSERT INTO device_values (host_id, metric, instance, kind, unit, text, at) SELECT h.id, 'listening_port', v.instance, 'gauge', '', v.text, now() FROM hosts h,
      (VALUES ('22/tcp', 'open to the network, ssh'), ('443/tcp', 'open to the network, nginx'), ('5432/tcp', 'this server only, postgresql'), ('8080/tcp', 'open to the network, docker')) v (instance, text)
      WHERE h.name = 'app-01';
    INSERT INTO device_values (host_id, metric, instance, kind, unit, value, text, at) SELECT h.id, v.metric, v.instance, 'gauge', '', v.value, v.text, now() FROM hosts h,
      (VALUES ('container_state', 'web', NULL, 'running'), ('container_cpu_pct', 'web', 4.0, NULL), ('container_memory', 'web', 310e6, NULL), ('container_restarts', 'web', 0, NULL),
        ('container_health', 'web', NULL, 'healthy'), ('container_uptime', 'web', 1123200, NULL), ('container_image', 'web', NULL, 'nginx:1.29'), ('container_ports', 'web', NULL, '8080:80, 8443:443'), ('container_address', 'web', NULL, '172.20.0.2'),
        ('container_state', 'mailer', NULL, 'restarting, exit code 1'), ('container_cpu_pct', 'mailer', 0, NULL), ('container_memory', 'mailer', 12e6, NULL), ('container_restarts', 'mailer', 7, NULL)) v (metric, instance, value, text)
      WHERE h.name = 'app-01';`)
  // Its disks, as they say themselves.
  sql(`
    INSERT INTO services (host_id, name, kind, params) SELECT id, 'Disk health sdb', 'agent', '{"part": "health", "metric": "disk_health", "instance": "sdb"}'::jsonb FROM hosts WHERE name = 'app-01';
    INSERT INTO device_offers (host_id, kind, metric, instance, name, recommend, first_seen) SELECT id, 'agent', 'disk_health', 'sdb', 'Disk health sdb', 'watch', now() FROM hosts WHERE name = 'app-01';
    INSERT INTO device_values (host_id, metric, instance, kind, unit, value, text, at) SELECT h.id, v.metric, v.instance, 'gauge', v.unit, v.value, v.text, now() FROM hosts h,
      (VALUES ('disks_looked', '', '', NULL, 'looked'),
        ('disk_power', 'sdb', '', NULL, 'awake'), ('disk_health', 'sdb', '', NULL, 'bad sectors, 8 could not be read and 16 were replaced'), ('disk_health_age', 'sdb', 's', 720, NULL), ('disk_verdict', 'sdb', '', NULL, 'passed'),
        ('disk_model', 'sdb', '', NULL, 'Example HDD 8 TB'), ('disk_serial', 'sdb', '', NULL, 'EXAMPLE01'), ('disk_kind', 'sdb', '', NULL, 'hard disk'), ('disk_size', 'sdb', 'B', 8e12, NULL), ('disk_temperature', 'sdb', 'C', 41, NULL),
        ('disk_powered_on', 'sdb', 's', 131500800, NULL), ('disk_sectors_unread', 'sdb', '', 8, NULL), ('disk_sectors_replaced', 'sdb', '', 16, NULL),
        ('disk_power', 'sdc', '', NULL, 'asleep'), ('disk_health', 'sdc', '', NULL, 'healthy'), ('disk_health_age', 'sdc', 's', 10800, NULL), ('disk_verdict', 'sdc', '', NULL, 'passed'), ('disk_model', 'sdc', '', NULL, 'Example HDD 4 TB'), ('disk_kind', 'sdc', '', NULL, 'hard disk'), ('disk_powered_on', 'sdc', 's', 49973760, NULL),
        ('disk_power', 'nvme0n1', '', NULL, 'awake'), ('disk_health', 'nvme0n1', '', NULL, 'healthy'), ('disk_health_age', 'nvme0n1', 's', 720, NULL), ('disk_verdict', 'nvme0n1', '', NULL, 'passed'), ('disk_model', 'nvme0n1', '', NULL, 'Example NVMe 1 TB'), ('disk_kind', 'nvme0n1', '', NULL, 'NVMe'), ('disk_temperature', 'nvme0n1', 'C', 46, NULL), ('disk_wear_pct', 'nvme0n1', '%', 31, NULL), ('disk_powered_on', 'nvme0n1', 's', 39744000, NULL)) v (metric, instance, unit, value, text)
      WHERE h.name = 'app-01';`)
  await page.getByRole('tab', { name: 'Overview' }).click()
  await page.reload()
  await expect(page.getByText(/Debian GNU\/Linux 13 .*.* · up 43 days/)).toBeVisible()
  // The server first, then its checks; a tab in trouble has its count behind the name.
  await expect(page.getByRole('tablist', { name: 'About this host' }).getByRole('tab')).toHaveText([/^Overview/, /^Disks/, /^Network/, /^System services/, /^Graphs/, /^History/, /^Services/, /^Settings/])
  // The first page has four numbers; each opens the tab with the rest.
  const glance = page.getByRole('list', { name: 'At a glance' })
  await expect(glance.getByRole('link')).toHaveCount(4)
  await expect(glance.getByRole('link', { name: /^Network/ })).toContainText('12.1 Mb/s in3 Mb/s out')
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/server.png`, fullPage: true })
  await glance.getByRole('link', { name: /^Fullest disk/ }).click()
  await expect(page).toHaveURL(/\?tab=disks$/)
  const disks = page.getByRole('table', { name: 'Disks' })
  await expect(disks.getByRole('row', { name: /^\/ / })).toContainText('35%')
  await expect(disks.getByRole('row', { name: /^\/var/ })).toContainText('Known after two days')
  await expect(disks.getByRole('link', { name: '/var' })).toHaveAttribute('href', /^\/services\/\d+$/)
  const health = page.getByRole('table', { name: 'Disk health' })
  await expect(health.getByRole('row').nth(1)).toContainText('Example HDD 8 TB · Hard disk▲ Bad sectors41 °C—4 y 2 mo')
  await expect(health.getByRole('link', { name: 'sdb' })).toHaveAttribute('href', /^\/services\/\d+$/)
  // One in trouble is open, the others are not.
  await expect(health).toContainText('8 sectors could not be read and 16 were replaced.')
  await expect(health.getByRole('row', { name: /nvme0n1/ })).toContainText('✓ Healthy46 °C31% used1 y 3 mo')
  await expect(health.getByRole('row', { name: /sdc/ })).toContainText('Asleep, healthy 3 h ago—')
  await expect(health.getByText('Serial number')).toHaveCount(1)
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/disk-health.png`, fullPage: true })
  await health.getByRole('button', { name: 'More about sdc' }).click()
  await expect(health.getByText('Serial number')).toHaveCount(2)
  await page.getByRole('tab', { name: 'Network' }).click()
  await expect(page.getByRole('table', { name: 'Network cards' }).getByRole('row', { name: /^eno1/ })).toContainText('12.1 Mb/s3 Mb/s')
  await page.getByRole('tab', { name: 'System services' }).click()
  const system = page.getByRole('table', { name: 'Linux services' })
  await expect(system.getByRole('row').nth(1)).toContainText('backup-sync✕ Failed, exit code 1')
  await expect(system.getByRole('row')).toHaveCount(11)
  await page.getByRole('button', { name: 'Show all 11' }).click()
  await expect(system.getByRole('row', { name: /ssh/ })).toContainText('Running')
  const containers = page.getByRole('table', { name: 'Docker containers' })
  await expect(containers.getByRole('row').nth(1)).toContainText('mailer▲ Restarting, exit code 1')
  await expect(containers.getByRole('row', { name: /web/ })).toContainText('✓ Healthy13 days04%296 MBnginx:1.298080 → 808443 → 443')
  await page.getByRole('button', { name: 'Columns' }).click()
  await page.getByRole('checkbox', { name: 'IP address' }).check()
  await page.keyboard.press('Escape')
  await expect(containers.getByRole('row', { name: /web/ })).toContainText('172.20.0.2')
  const ports = page.getByRole('table', { name: 'Open ports' })
  await expect(ports.getByRole('row')).toHaveCount(5)
  await expect(ports.getByRole('row').nth(3)).toContainText('8080/tcpOpen to the networkcontainer web')
  await expect(ports.getByRole('row').nth(4)).toContainText('5432/tcpThis server onlypostgresql')
  if (process.env.SHOTS) await page.locator('section', { has: ports }).last().screenshot({ path: `${process.env.SHOTS}/ports.png` })
  // Two are no long list; the services can be searched, filtered and sorted.
  await expect(page.getByRole('searchbox', { name: 'Find a container' })).toHaveCount(0)
  await containers.getByRole('button', { name: 'CPU' }).click()
  await expect(containers.getByRole('row').nth(1)).toContainText('web')
  await expect(containers.getByRole('columnheader', { name: 'CPU' })).toHaveAttribute('aria-sort', 'descending')
  await page.getByRole('searchbox', { name: 'Find a service' }).fill('SYNC')
  await expect(system.getByRole('row')).toHaveCount(2)
  await page.getByRole('searchbox', { name: 'Find a service' }).fill('')
  const states = page.getByRole('search', { name: 'Linux services' }).getByLabel('State')
  await states.selectOption('trouble')
  await expect(system.getByRole('row')).toHaveCount(2)
  await states.selectOption('')
  await expect(system.getByRole('row')).toHaveCount(12)
  // What had tabs of its own is behind the services.
  await page.getByRole('tab', { name: /^Services/ }).click()
  // A check of one's own. The agent of this server only exists in the database.
  await page.getByRole('link', { name: 'Add a check' }).click()
  await expect(page.getByRole('heading', { level: 1, name: 'Add a check' })).toBeVisible()
  await page.getByLabel('File or folder on app-01').fill('backup')
  await page.getByLabel('Name').fill('Database backup')
  await page.getByRole('button', { name: 'Look now' }).click()
  await expect(page.getByText('Enter the whole path on this server')).toBeVisible()
  await page.getByLabel('File or folder on app-01').fill('/srv/backup/*.dump')
  await page.getByRole('button', { name: 'Look now' }).click()
  await expect(page.getByText("The host's agent is not connected.")).toBeVisible()
  await page.route('**/agent/look', (route) => route.fulfill({ json: { state: 'there', files: 14, bytes: 9e9, more: false, newest: { name: 'orders-2026-12-26.dump', age: 25_200, bytes: 851_443_712 } } }))
  await page.getByRole('button', { name: 'Look now' }).click()
  await expect(page.getByRole('region', { name: 'What is there now' })).toContainText('14 files, newest orders-2026-12-26.dump, 7 h old, 812 MB')
  await page.getByRole('checkbox', { name: 'the newest file is older than' }).check()
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/add-check.png` })
  await page.getByRole('button', { name: 'Add check' }).click()
  await services.getByRole('link', { name: 'Database backup', exact: true }).click()
  await expect(page.getByRole('table', { name: 'Thresholds' })).toContainText('Warning when the newest file is older than1 day 2 h')
  await page.getByRole('button', { name: 'Edit' }).click()
  await page.getByLabel('How much: the newest file is older than').fill('2')
  await page.getByLabel('Unit: the newest file is older than').selectOption('days')
  await page.getByRole('button', { name: 'Save' }).click()
  await expect(page.getByRole('table', { name: 'Thresholds' })).toContainText('2 days')
  await page.goBack()
  // One of its jobs.
  sql(`
    INSERT INTO device_values (host_id, metric, instance, kind, unit, value, text, at) SELECT h.id, v.metric, 'backup', 'gauge', v.unit, v.value, v.text, now() FROM hosts h,
      (VALUES ('job_state', '', NULL, 'worked'), ('job_age', 's', 25200, NULL)) v (metric, unit, value, text) WHERE h.name = 'app-01';`)
  await page.getByRole('tab', { name: /^Services/ }).click()
  await page.getByRole('link', { name: 'Add a check' }).click()
  await page.getByRole('button', { name: /^Scheduled job/ }).click()
  await page.getByLabel('Job on app-01').selectOption('backup')
  await expect(page.getByText('Now: Worked, began 7 h ago')).toBeVisible()
  await expect(page.getByLabel('Name', { exact: false }).last()).toHaveValue('backup')
  await page.getByRole('checkbox', { name: 'it has not begun for' }).check()
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/add-job.png` })
  await page.getByRole('button', { name: 'Get an address' }).click()
  await expect(page.getByRole('dialog', { name: 'Add: Push' })).toBeVisible()
  await page.getByRole('button', { name: 'Cancel' }).click()
  await page.getByRole('button', { name: 'Add check' }).click()
  await services.getByRole('link', { name: 'backup', exact: true }).click()
  await expect(page.getByRole('table', { name: 'Thresholds' })).toContainText('Warning when it has not begun for1 day 2 h')
  await page.goBack()
  // A program, by its name.
  await page.route('**/agent/programs', (route) => route.fulfill({ json: [{ name: 'nginx', count: 3, memory: 42_991_616 }] }))
  await page.getByRole('tab', { name: /^Services/ }).click()
  await page.getByRole('link', { name: 'Add a check' }).click()
  await page.getByRole('button', { name: /^Program/ }).click()
  await page.getByLabel('Program on app-01').fill('nginx')
  await expect(page.getByText('Now: 3 run, 41 MB of memory')).toBeVisible()
  await page.getByRole('checkbox', { name: 'fewer run than' }).check()
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/add-program.png` })
  await page.getByRole('button', { name: 'Add check' }).click()
  await services.getByRole('link', { name: 'nginx', exact: true }).click()
  await expect(page.getByRole('table', { name: 'Thresholds' })).toContainText('Warning when fewer run than2')
  await page.goBack()
  // Words in a log.
  await page.getByRole('tab', { name: /^Services/ }).click()
  await page.getByRole('link', { name: 'Add a check' }).click()
  await page.getByRole('button', { name: /^Log file/ }).click()
  // The form is long, and the messages of before lie on its last button.
  await clearMessages(page)
  await page.getByLabel('Log file on app-01').fill('/var/log/nginx/error.log')
  await page.getByLabel('Name', { exact: false }).first().fill('Web server log')
  await page.getByLabel('Warning when a line has').fill('error\ntime*out')
  await page.getByLabel('Critical when a line has').fill('no space left on device')
  await expect(page.getByText('sudo sentinel-agent logs allow /var/log/nginx')).toBeVisible()
  if (process.env.SHOTS) {
    await page.setViewportSize({ width: 1440, height: 1230 })
    await page.screenshot({ path: `${process.env.SHOTS}/add-log.png` })
    await page.setViewportSize({ width: 1440, height: 900 })
  }
  await page.getByLabel('Warning when a line has').fill('')
  await page.getByLabel('Critical when a line has').fill('')
  await page.getByRole('button', { name: 'Add check' }).click()
  await expect(page.getByText('Enter what to look for, here or under Critical.')).toBeVisible()
  await page.getByLabel('Warning when a line has').fill('error\ntime*out')
  await page.getByLabel('Critical when a line has').fill('no space left on device')
  await page.getByRole('button', { name: 'Add check' }).click()
  await services.getByRole('link', { name: 'Web server log', exact: true }).click()
  await expect(page.getByRole('table', { name: 'Thresholds' })).toContainText('Warning when a line haserror, time*out')
  await page.getByRole('button', { name: 'Edit' }).click()
  await page.getByLabel('It stays a problem for').selectOption('4 h')
  await page.getByRole('button', { name: 'Save' }).click()
  await expect(page.getByRole('table', { name: 'Thresholds' })).toContainText('A problem for4 h')
  await page.goBack()
  // What a script on the server says.
  sql(`
    INSERT INTO device_offers (host_id, kind, metric, instance, name, recommend, first_seen) SELECT h.id, 'agent', 'script_check', v.name, v.name, 'offer', now() FROM hosts h, (VALUES ('Backup age'), ('Mail queue'), ('License')) v (name) WHERE h.name = 'app-01';
    INSERT INTO device_values (host_id, metric, instance, kind, unit, text, at) SELECT h.id, v.metric, v.instance, 'gauge', '', v.text, now() FROM hosts h,
      (VALUES ('script_check', 'Backup age', 'ok, The last backup is 7 hours old'), ('script_check', 'Mail queue', 'warning, 120 messages wait'), ('script_check', 'License', 'ok, 212 days left'),
        ('script_state', 'backup.sh', 'worked, 3 checks'), ('script_state', 'old.sh', 'failed, others may change it: sudo chmod go-w /etc/sentinel-agent/checks/old.sh')) v (metric, instance, text)
      WHERE h.name = 'app-01';`)
  await page.getByRole('tab', { name: /^Services/ }).click()
  await page.getByRole('link', { name: 'Add a check' }).click()
  await page.getByRole('button', { name: /^Your own script/ }).click()
  await expect(page.getByText('Warning: 120 messages wait')).toBeVisible()
  await expect(page.getByText(/^old\.sh: others may change it/)).toBeVisible()
  await expect(page.getByText('/etc/sentinel-agent/checks', { exact: true })).toBeVisible()
  await expect(page.getByRole('button', { name: 'Add check' })).toBeDisabled()
  await clearMessages(page)
  await page.getByRole('checkbox', { name: 'Backup age' }).check()
  await page.getByRole('checkbox', { name: 'Mail queue' }).check()
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/add-script.png`, fullPage: true })
  await page.getByRole('button', { name: 'Add check' }).click()
  await expect(page.getByText('Backup age and 1 more were added')).toBeVisible()
  await expect(services.getByRole('link', { name: 'Mail queue', exact: true })).toBeVisible()
  await page.getByRole('tab', { name: /^Services/ }).click()
  await page.getByRole('button', { name: /^Everything it reports \(\d+\)$/ }).click()
  await expect(page.getByRole('table', { name: 'All data' })).toBeVisible()
  await page.getByRole('button', { name: 'What Sentinel checks' }).click()
  await page.getByRole('button', { name: 'Triggers' }).click()
  await expect(page.getByText('No triggers yet')).toBeVisible()
  await page.getByRole('tab', { name: 'Settings' }).click()
  const agent = page.getByRole('region', { name: 'Agent', exact: true })
  await expect(agent).toContainText('On time')
  await expect(agent).toContainText('2 users')
  await expect(page.getByRole('region', { name: 'About' })).toContainText('TypeServer')
  await expect(agent.getByRole('link', { name: 'All agents' })).toBeVisible()
  await page.getByRole('tab', { name: 'Overview' }).click()

  // Someone stops the agent: one problem, and what it said before is old.
  sql(`
    UPDATE agents SET last_seen_at = now() - interval '5 minutes' WHERE hostname = 'app-01';
    WITH down AS (INSERT INTO problems (host_id, service, severity, output, opened_at, last_change_at)
      SELECT id, '', 'high', 'Someone stopped the agent on the host. No report for 5 min.', now(), now() FROM hosts WHERE name = 'app-01' RETURNING id, host_id)
    INSERT INTO problems (host_id, service, severity, output, opened_at, last_change_at, root_id)
      SELECT host_id, v.service, 'average', 'Not known: the agent does not report.', now(), now(), id FROM down, (VALUES ('CPU'), ('Swap')) v (service);`)
  await page.reload()
  const open = page.getByRole('region', { name: 'Open problems' })
  await expect(open.getByRole('listitem')).toHaveCount(1)
  await expect(open).toContainText('The agent was stopped')
  await expect(open).toContainText('2 other checks are not OK because of this.')
  await expect(page.getByText('These values are old.')).toBeVisible()
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/silent.png`, fullPage: true })
  await open.getByRole('button', { name: 'Show' }).click()
  await expect(open.getByRole('listitem')).toHaveCount(3)
  await open.getByRole('link', { name: 'The agent was stopped' }).click()
  await expect(page.getByRole('heading', { level: 1, name: 'The agent on app-01 was stopped' })).toBeVisible()
  sql(`DELETE FROM problems WHERE host_id = (SELECT id FROM hosts WHERE name = 'app-01'); UPDATE agents SET last_seen_at = now() WHERE hostname = 'app-01';`)
})

test('a service of a server is not monitored any more', async ({ page }) => {
  // It reports, and another server has one of its services too.
  sql(`
    WITH h AS (INSERT INTO hosts (folder_id, name, address, check_mode) SELECT folder_id, 'app-05', '10.20.4.15', 'agent' FROM hosts WHERE name = 'fs-02' RETURNING id)
    INSERT INTO agents (public_key, state, host_id, version, hostname, os, os_name, kernel, arch, address)
    SELECT decode(repeat('b7', 32), 'hex'), 'trusted', h.id, '2.0.0', 'app-05', 'linux', 'Debian GNU/Linux 13 (trixie)', '6.12', 'x86_64', '10.20.4.15' FROM h;
    INSERT INTO services (host_id, name, kind, params) SELECT id, 'Agent reports', 'agent', '{"part": "answers"}'::jsonb FROM hosts WHERE name = 'app-05';
    INSERT INTO device_values (host_id, metric, instance, kind, unit, text, at) SELECT h.id, 'service_state', v.instance, 'gauge', '', v.text, now() FROM hosts h,
      (VALUES ('backup-sync', 'failed, exit code 1'), ('cron', 'running'), ('nginx', 'running')) v (instance, text) WHERE h.name = 'app-05';`)
  await page.goto('/hosts')
  await page.getByRole('link', { name: 'app-05', exact: true }).click()
  await page.getByRole('tab', { name: 'System services' }).click()
  const system = page.getByRole('table', { name: 'Linux services' })
  await expect(system.getByRole('row')).toHaveCount(4)
  // The switches are there once a check of all services is.
  await expect(system.getByRole('switch')).toHaveCount(0)
  sql(`
    INSERT INTO services (host_id, name, kind, params) SELECT id, 'Services', 'agent', '{"part": "health", "metric": "services_trouble", "instance": ""}'::jsonb FROM hosts WHERE name = 'app-05';
    INSERT INTO device_offers (host_id, kind, metric, instance, name, recommend, first_seen) SELECT h.id, 'agent', v.metric, v.instance, v.name, 'offer', now() FROM hosts h,
      (VALUES ('services_trouble', '', 'Services'), ('service_state', 'backup-sync', 'Service backup-sync'), ('service_state', 'cron', 'Service cron')) v (metric, instance, name) WHERE h.name = 'app-05';
    INSERT INTO device_offers (host_id, kind, metric, instance, name, recommend, first_seen) SELECT id, 'agent', 'service_state', 'backup-sync', 'Service backup-sync', 'offer', now() FROM hosts WHERE name = 'fs-02';`)
  await page.reload()
  const monitor = system.getByRole('switch', { name: 'Monitor backup-sync' })
  await expect(monitor).toBeChecked()
  await monitor.click()
  await expect(monitor).not.toBeChecked()
  await expect(system.getByRole('row').nth(1)).toContainText('backup-syncFailed, exit code 1Off')
  await expect(page.getByText('none in trouble · 1 not monitored')).toBeVisible()
  await expect(page.getByText('backup-sync is not monitored any more on this server. The warning about it ends within a minute.')).toBeVisible()
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/monitor.png` })
  await page.getByRole('button', { name: 'Turn off on 1 other server too' }).click()
  await expect(page.getByText('backup-sync is not monitored any more on this server and 1 other server.')).toBeVisible()
  await page.getByRole('button', { name: 'Undo' }).click()
  await expect(monitor).toBeChecked()
  await expect(page.getByText('1 in trouble', { exact: true })).toBeVisible()
  await monitor.click()
  await expect(page.getByRole('button', { name: 'Turn off on 1 other server too' })).toBeVisible()
  // After a while it is at the end of the list.
  await page.reload()
  await expect(system.getByRole('row').last()).toContainText('backup-sync')
})

test('a host that is there already gets the agent', async ({ page }) => {
  sql(`INSERT INTO hosts (folder_id, name, address, created_at) SELECT id, 'files-09', '10.20.4.39', now() - INTERVAL '1 day' FROM folders WHERE name = 'HQ';`)
  await page.goto('/hosts?q=files-09')
  await page.getByRole('link', { name: 'files-09', exact: true }).click()
  await page.getByRole('button', { name: 'More', exact: true }).click()
  await page.getByRole('link', { name: 'Install the agent' }).click()
  await expect(page.getByRole('heading', { level: 1, name: 'Install the agent on files-09' })).toBeVisible()
  await expect(page.getByText('The host keeps its history, checks and settings.')).toBeVisible()
  await page.getByRole('button', { name: 'Show the command' }).click()
  await expect(page.getByText('Works once, for 24 hours')).toBeVisible()
  // Its token is for that host alone.
  sql(`
    INSERT INTO agents (public_key, state, host_id, version, hostname, os, os_name, kernel, arch, address, token_id)
    SELECT decode(repeat('a9', 32), 'hex'), 'trusted', t.host_id, '2.0.0', 'files-09', 'linux', 'Debian GNU/Linux 13 (trixie)', '6.12', 'x86_64', '10.20.4.39', t.id FROM agent_tokens t JOIN hosts h ON h.id = t.host_id WHERE h.name = 'files-09' ORDER BY t.id DESC LIMIT 1;`)
  await expect(page.getByRole('status').getByRole('link', { name: 'files-09' })).toBeVisible()
  await expect(page.getByText('✓ Joined')).toBeVisible()
  await expect(page.getByRole('region', { name: 'What should Sentinel watch on files-09?' })).toBeVisible()
  await page.getByRole('link', { name: 'Back to the host' }).click()
  await expect(page.getByRole('heading', { level: 1, name: 'files-09' })).toBeVisible()
})

test('an agent waits for approval, and one is removed', async ({ page }) => {
  sql(`
    WITH h AS (INSERT INTO hosts (folder_id, name, address, check_mode) VALUES (1, 'agent-old-01', '10.20.4.21', 'agent') RETURNING id)
    INSERT INTO agents (public_key, state, reason, host_id, version, hostname, os, os_name, kernel, arch, address)
    SELECT decode(repeat('b1', 32), 'hex'), 'trusted', '', h.id, '2.0.0', 'agent-old-01', 'linux', 'Ubuntu 24.04 LTS', '6.8', 'x86_64', '10.20.4.21'::inet FROM h
    UNION ALL SELECT decode(repeat('b2', 32), 'hex'), 'waiting', 'used_token', NULL, '2.0.0', 'agent-new-01', 'linux', 'Ubuntu 24.04 LTS', '6.8', 'x86_64', '10.20.4.22'::inet;`)
  await page.goto('/hosts')
  await page.getByRole('navigation', { name: 'Parts of Hosts' }).getByRole('link', { name: 'Agents 1 waiting' }).click()
  const waiting = page.getByRole('region', { name: 'Waiting for approval' })
  await expect(waiting).toContainText('Token used up')
  await waiting.getByRole('button', { name: 'Approve agent-new-01' }).click()
  const dialog = page.getByRole('dialog', { name: 'Approve agent-new-01' })
  await expect(dialog.getByRole('radio', { name: 'A new host' })).toBeChecked()
  await dialog.getByRole('textbox', { name: 'Name' }).fill('app-02')
  await dialog.getByRole('button', { name: 'Approve' }).click()
  await expect(dialog).toBeHidden()
  await expect(waiting).toBeHidden()
  const agents = page.getByRole('table', { name: 'Agents' })
  await expect(agents.getByRole('row', { name: /app-02/ })).toContainText('Reports')

  const old = agents.getByRole('row', { name: /agent-old-01/ })
  await old.getByRole('button', { name: 'More' }).click()
  await page.getByRole('button', { name: /^Remove the agent…/ }).click()
  const remove = page.getByRole('dialog', { name: 'Remove the agent of agent-old-01?' })
  await expect(remove).toContainText('sudo apt purge sentinel-agent')
  await remove.getByRole('button', { name: 'Remove the agent' }).click()
  await expect(old).toContainText('Removed')
  await page.getByLabel('State').selectOption('revoked')
  await expect(agents.getByRole('row', { name: /app-02/ })).toHaveCount(0)
})

test('an agent that looks like a host asks whether it is that one', async ({ page }) => {
  sql(`
    INSERT INTO hosts (folder_id, name, address, created_at) VALUES (1, 'Mail 09', '10.20.4.49', now() - INTERVAL '1 day');
    INSERT INTO agents (public_key, state, reason, match_host_id, match_by, version, hostname, os, os_name, kernel, arch, address)
    SELECT decode(repeat(v.key, 32), 'hex'), 'waiting', v.reason, h.id, v.by, '2.0.0', v.name, 'linux', 'Ubuntu 24.04 LTS', '6.8', 'x86_64', '10.20.4.49'::inet
    FROM hosts h, (VALUES ('c1', 'same_name', 'name', 'mail-09'), ('c2', 'same_address', 'address', 'web-09')) v (key, reason, by, name) WHERE h.name = 'Mail 09';`)
  await page.goto('/hosts/agents')
  const waiting = page.getByRole('region', { name: 'Waiting for approval' })
  await expect(waiting).toContainText('A host with this name exists. Is it the same server? It may be Mail 09.')
  await waiting.getByRole('button', { name: 'web-09 is a new server' }).click()
  const dialog = page.getByRole('dialog', { name: 'Approve web-09' })
  await expect(dialog.getByRole('radio', { name: 'A new host' })).toBeChecked()
  await dialog.getByRole('button', { name: 'Approve' }).click()
  await expect(dialog).toBeHidden()
  await waiting.getByRole('button', { name: 'mail-09 is the same server as Mail 09' }).click()
  await expect(page.getByText('mail-09 joined Mail 09')).toBeVisible()
  const agents = page.getByRole('table', { name: 'Agents' })
  await expect(agents.getByRole('row', { name: /Mail 09/ })).toContainText('Reports')
  await expect(agents.getByRole('row', { name: /web-09/ })).toContainText('Reports')
})

test('an agent is updated, and says why that did not work', async ({ page }) => {
  // The release that the image has beside the web pages.
  const folder = join(import.meta.dirname, '../dist/agent')
  const files = [join(folder, 'release.txt'), join(folder, 'release.sig')]
  mkdirSync(folder, { recursive: true })
  writeFileSync(files[0]!, `Sentinel agent release 1\nnumber 7\nversion 2.0.4\n${'b'.repeat(64)}  linux-amd64/sentinel-agent\n`)
  writeFileSync(files[1]!, 'signed\n')
  try {
    sql(`
      WITH h AS (INSERT INTO hosts (folder_id, name, address, check_mode) VALUES (1, 'update-01', '10.20.4.61', 'agent') RETURNING id)
      INSERT INTO agents (public_key, state, host_id, version, hostname, os, os_name, kernel, arch, address, program)
      SELECT decode(repeat('e1', 32), 'hex'), 'trusted', h.id, '2.0.3', 'update-01', 'linux', 'Ubuntu 24.04 LTS', '6.8', 'x86_64', '10.20.4.61'::inet, repeat('a', 64) FROM h;`)
    await page.goto('/hosts/agents')
    const row = page.getByRole('table', { name: 'Agents' }).getByRole('row', { name: /update-01/ })
    await expect(row).toContainText('2.0.3Update')
    await page.getByRole('button', { name: 'Update 1 agent' }).click()
    await page.getByRole('dialog', { name: 'Update the agent of update-01?' }).getByRole('button', { name: 'Update' }).click()
    await expect(page.getByText('The agent is being updated')).toBeVisible()
    // Nobody is there: this agent is only a row in the database.
    await page.reload()
    await expect(row).toContainText('Update failed')
  } finally {
    for (const file of files) rmSync(file, { force: true })
  }
})

test('the agent is taken off a host, and a host with one is deleted', async ({ page }) => {
  sql(`
    WITH h AS (INSERT INTO hosts (folder_id, name, check_mode) VALUES (1, 'files-19', 'agent'), (1, 'files-20', 'agent') RETURNING id, name),
      s AS (INSERT INTO services (host_id, name, kind, params) SELECT h.id, v.name, v.kind, v.params::jsonb FROM h, (VALUES ('Agent reports', 'agent', '{"part": "reports"}'), ('CPU', 'agent', '{"part": "health", "metric": "cpu_pct", "instance": ""}'), ('Files', 'tcp', '{"port": 445}')) v (name, kind, params))
    INSERT INTO agents (public_key, state, host_id, version, hostname, os, os_name, kernel, arch)
    SELECT decode(repeat('d' || right(h.name, 1), 32), 'hex'), 'trusted', h.id, '2.0.0', h.name, 'linux', 'AlmaLinux 9.6', '5.14', 'x86_64' FROM h;`)
  await page.goto('/hosts?q=files-19')
  await page.getByRole('link', { name: 'files-19', exact: true }).click()
  const menu = page.getByRole('button', { name: 'More', exact: true })
  await menu.click()
  await page.getByRole('button', { name: 'Remove the agent…' }).click()
  const remove = page.getByRole('dialog', { name: 'Remove the agent of files-19?' })
  await expect(remove).toContainText('sudo dnf remove sentinel-agent')
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/remove-agent.png` })
  await remove.getByRole('button', { name: 'Remove the agent' }).click()
  await expect(remove).toBeHidden()
  const services = page.getByRole('table', { name: 'Services' })
  await expect(services.getByRole('link', { name: 'Files', exact: true })).toBeVisible()
  await expect(services.getByRole('link', { name: 'CPU', exact: true })).toHaveCount(0)
  await menu.click()
  await expect(page.getByRole('link', { name: 'Install the agent' })).toBeVisible()

  await page.goto('/hosts?q=files-20')
  await page.getByRole('link', { name: 'files-20', exact: true }).click()
  await menu.click()
  await page.getByRole('button', { name: 'Delete…' }).click()
  const gone = page.getByRole('dialog', { name: 'Delete files-20?' })
  await expect(gone).toContainText('An agent runs on it.')
  await expect(gone).toContainText('sudo dnf remove sentinel-agent')
  if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/delete-host.png` })
  await gone.getByRole('button', { name: 'Delete host' }).click()
  await expect(page.getByText('files-20 was deleted')).toBeVisible()
})
