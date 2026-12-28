import { spawn, type ChildProcess } from 'node:child_process'
import { readFileSync, rmSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { expect, test } from './test'
import { STATE } from './seed'

const BIN = join(import.meta.dirname, '../..', process.env.CARGO_TARGET_DIR ?? 'target', 'debug/sentinel-simdevice')
const FILE = join(STATE, 'switch.txt')
const PORT = 3222

let device: ChildProcess
test.beforeAll(async () => {
  rmSync(FILE, { force: true })
  device = spawn(BIN, ['ssh', `127.0.0.2:${PORT}`, 'cisco', FILE], { stdio: ['ignore', 'pipe', 'inherit'] })
  await new Promise((on, off) => {
    device.stdout?.once('data', on)
    device.once('exit', () => off(new Error('the switch did not start')))
  })
})
test.afterAll(() => device.kill())

test('a switch is copied, a change shows, and a rule finds what is wrong', async ({ page }) => {
  // Every sign-in to the switch takes a moment.
  test.slow()
  await page.goto('/tools/configs')
  // The API as the page uses it: the form for a host has its own test.
  const post = async (method: 'post' | 'put', path: string, data: object) => {
    const r = await page.request[method](`/api/v2${path}`, { data })
    expect(r.ok(), `${path}: ${await r.text()}`).toBe(true)
    return (await r.json().catch(() => ({}))) as { id: number }
  }
  const { id: host } = await post('post', '/hosts', { name: 'acc-sw-07', folder_id: 1, address: '127.0.0.2', check: { mode: 'icmp' } })
  await post('put', `/hosts/${host}/settings/ssh.port`, { value: PORT })
  await post('put', `/hosts/${host}/settings/config.system`, { value: 'cisco_ios' })
  const ssh = await post('post', '/credentials', { name: 'config-ro', kind: 'ssh', user: 'sentinel', password: 'example-password', folders: [1] })

  // Without a sign-in nothing happens, and the page offers to choose one.
  await page.goto(`/hosts/${host}?tab=config`)
  await expect(page.getByText('No sign-in')).toBeVisible()
  await page.getByRole('button', { name: 'Sign-in' }).click()
  const dialog = page.getByRole('dialog', { name: 'SSH credentials' })
  await dialog.getByLabel('SSH credentials').selectOption(String(ssh.id))
  await dialog.getByRole('button', { name: 'Save' }).click()
  await expect(dialog).toBeHidden()
  await page.getByRole('button', { name: 'Back up now' }).click()
  await expect(page.getByText('Backed up')).toBeVisible()
  const text = page.getByRole('table', { name: 'Whole configuration' })
  await expect(text).toContainText('hostname acc-sw-01')
  await expect(text).toContainText('enable secret 5 ••••••')

  // Somebody changes it.
  writeFileSync(FILE, readFileSync(FILE, 'utf8').replace(' description Break room', ' description Lobby'))
  await page.waitForTimeout(500)
  await page.getByRole('button', { name: 'Back up now' }).click()
  const versions = page.getByRole('navigation', { name: 'Versions' }).getByRole('button')
  await expect(versions).toHaveCount(2)
  await versions.first().click()
  const changed = page.getByRole('table', { name: 'What changed' })
  await expect(changed.getByRole('row', { name: /added description Lobby/ })).toBeVisible()
  await expect(changed.getByRole('row', { name: /removed description Break room/ })).toBeVisible()

  // An administrator with a fresh second step may see the passwords.
  await page.getByRole('button', { name: 'Whole configuration' }).click()
  await page.getByRole('button', { name: 'Show secrets' }).click()
  await expect(text).toContainText('enable secret 5 $1$made')
  await page.getByRole('button', { name: 'Hide secrets' }).click()
  await expect(text).not.toContainText('$1$made')

  // A rule it breaks.
  await page.goto('/tools/configs?tab=rules')
  await expect(page.getByRole('table', { name: 'Rules' }).getByRole('row', { name: /No Telnet \(Cisco\)/ })).toContainText('✓ 1 of 1 meets it')
  await page.getByRole('button', { name: '+ Rule' }).click()
  const rule = page.getByRole('dialog', { name: 'New rule' })
  await rule.getByLabel('Name').fill('No description Lobby')
  await rule.getByLabel('The configuration').selectOption('must not have any of these lines')
  await rule.getByRole('textbox', { name: 'Lines' }).fill('description Lobby*')
  await rule.getByRole('checkbox', { name: 'Cisco IOS and IOS-XE' }).check()
  await rule.getByRole('button', { name: 'Save' }).click()
  await expect(rule).toBeHidden()
  await page.getByRole('row', { name: /No description Lobby/ }).getByRole('button', { name: /1 of 1 breaks it/ }).click()
  await expect(page.getByRole('table', { name: 'Devices' }).getByRole('row', { name: /acc-sw-07/ })).toContainText('▲ 1 broken')
  await page.getByRole('link', { name: 'acc-sw-07' }).click()
  await expect(page.getByRole('region', { name: 'Broken rules' })).toContainText('description Lobby')

  await page.goto('/tools/configs?tab=changes')
  const change = page.getByRole('table', { name: 'Changes' }).getByRole('row', { name: /acc-sw-07/ })
  await expect(change).toContainText('+1 −1')
  await expect(change).toContainText('interface GigabitEthernet1/0/7')

  // It pings, from an address of its own choice.
  await page.goto('/tools/network?tool=ping&target=10.20.0.5')
  await page.getByRole('combobox', { name: 'From' }).selectOption('acc-sw-07')
  await expect(page.getByRole('spinbutton', { name: 'Bytes' })).toBeHidden()
  await page.getByRole('spinbutton', { name: 'Pings' }).fill('3')
  await page.getByRole('button', { name: 'Run', exact: true }).click()
  const result = page.getByRole('region', { name: 'Result' })
  // The sign-in, three pings a second apart and the goodbye take close to 5 seconds.
  await expect(result).toContainText('Finished', { timeout: 20_000 })
  await expect(result).toContainText('from acc-sw-07')
  await expect(page.getByLabel('Numbers')).toContainText('3 of 3')
  await result.getByText('What acc-sw-07 answered').click()
  await expect(result).toContainText('Success rate is 100 percent')
  await page.reload()
  await expect(page.getByRole('combobox', { name: 'From' })).toHaveValue(String(host))

  // Another device at its address gets no password until somebody says so.
  device.kill()
  await new Promise((on) => device.once('exit', on))
  device = spawn(BIN, ['ssh', `127.0.0.2:${PORT}`, 'cisco', FILE], { stdio: ['ignore', 'pipe', 'inherit'] })
  await new Promise((on) => device.stdout?.once('data', on))
  await page.goto(`/hosts/${host}?tab=config`)
  await page.getByRole('button', { name: 'Back up now' }).click()
  await page.getByRole('button', { name: 'Accept the new key' }).click()
  await expect(page.getByText('This device has a new SSH key.')).toBeHidden()
  await expect(page.getByText('Backed up')).toBeVisible()

  await page.request.delete(`/api/v2/hosts/${host}`)
})
