import { spawn, type ChildProcess } from 'node:child_process'
import { rmSync } from 'node:fs'
import { join } from 'node:path'
import { expect, test } from './test'
import { STATE } from './seed'

const BIN = join(import.meta.dirname, '../..', process.env.CARGO_TARGET_DIR ?? 'target', 'debug/sentinel-simdevice')
const FILE = join(STATE, 'own-switch.txt')
const PORT = 3223

let device: ChildProcess
test.beforeAll(async () => {
  rmSync(FILE, { force: true })
  device = spawn(BIN, ['ssh', `127.0.0.3:${PORT}`, 'cisco', FILE], { stdio: ['ignore', 'pipe', 'inherit'] })
  await new Promise((on, off) => {
    device.stdout?.once('data', on)
    device.once('exit', () => off(new Error('the switch did not start')))
  })
})
test.afterAll(() => device.kill())

// A sign-in to the switch takes seconds, and a copy that runs by itself can go first.
const SLOW = { timeout: 15_000 }

test('a credential of your own signs in where you choose it', async ({ page }) => {
  // Every sign-in to the switch takes a moment.
  test.slow()
  await page.goto('/profile')
  const send = async (method: 'post' | 'put', path: string, data: object) => {
    const r = await page.request[method](`/api/v2${path}`, { data })
    expect(r.ok(), `${path}: ${await r.text()}`).toBe(true)
    return (await r.json().catch(() => ({}))) as { id: number }
  }
  const { id: host } = await send('post', '/hosts', { name: 'acc-sw-08', folder_id: 1, address: '127.0.0.3', check: { mode: 'icmp' } })
  await send('put', `/hosts/${host}/settings/ssh.port`, { value: PORT })
  await send('put', `/hosts/${host}/settings/config.system`, { value: 'cisco_ios' })

  // Made under the profile, and tried before it is saved.
  const card = page.getByRole('region', { name: 'Your credentials' })
  await card.getByRole('button', { name: '+ Credential' }).click()
  const dialog = page.getByRole('dialog', { name: 'New credential, only for you' })
  await dialog.getByLabel('Name').fill('My RADIUS sign-in')
  await dialog.getByLabel('User').fill('sentinel')
  await dialog.getByLabel(/^Password/).fill('example-password')
  await dialog.getByRole('button', { name: 'Choose a host' }).click()
  await dialog.getByRole('searchbox', { name: 'Search hosts' }).fill('acc-sw-08')
  await dialog.getByRole('list', { name: 'Found' }).getByRole('button', { name: /acc-sw-08/ }).click()
  await dialog.getByRole('button', { name: 'Test', exact: true }).click()
  // The device gets nothing before you say so.
  const first = page.getByRole('dialog', { name: 'First sign-in to acc-sw-08' })
  await expect(first).toContainText(`127.0.0.3:${PORT}`)
  await expect(first).toContainText('SHA256:')
  await first.getByRole('button', { name: 'Cancel' }).click()
  await expect(dialog).toContainText('Nothing was sent to the device.')
  await dialog.getByRole('button', { name: 'Test', exact: true }).click()
  await first.getByRole('button', { name: 'It’s the right device' }).click()
  await expect(dialog.getByText('acc-sw-08 accepts it.')).toBeVisible(SLOW)
  await dialog.getByRole('button', { name: 'Save' }).click()
  await expect(dialog).toBeHidden()
  await expect(card.getByRole('row', { name: /My RADIUS sign-in/ })).toContainText('sentinel')

  // A ping from the switch. It was asked about once, so not again.
  await page.goto('/tools/network?tool=ping&target=10.20.9.5')
  await page.getByLabel('From').selectOption({ label: 'acc-sw-08' })
  await page.getByLabel('Pings').fill('2')
  // Other tests can have added a shared one, which would go first.
  await page.getByLabel('Sign in as').selectOption('My RADIUS sign-in (yours)')
  await page.getByRole('button', { name: 'Run', exact: true }).click()
  const result = page.getByRole('region', { name: 'Result' })
  await expect(result).toContainText('signed in as you')
  await expect(result).toContainText('Finished', SLOW)
  await result.getByRole('button', { name: 'Run again' }).click()
  await expect(result).toContainText('Finished', SLOW)

  // And a copy of its configuration.
  await page.goto(`/hosts/${host}?tab=config`)
  await page.getByLabel('Sign in as').selectOption('My RADIUS sign-in (yours)')
  await page.getByRole('button', { name: 'Back up now' }).click()
  await expect(page.getByRole('table', { name: 'Whole configuration' })).toContainText('hostname acc-sw-01', SLOW)

  await page.goto('/profile')
  await expect(card.getByRole('row', { name: /My RADIUS sign-in/ })).toContainText('acc-sw-08')
  await card.getByRole('button', { name: 'Delete My RADIUS sign-in' }).click()
  await page.getByRole('dialog').getByRole('button', { name: 'Delete' }).click()
  await expect(card.getByRole('row', { name: /My RADIUS sign-in/ })).toBeHidden()
})
