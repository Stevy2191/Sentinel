import { spawn, type ChildProcess } from 'node:child_process'
import { readFileSync, rmSync } from 'node:fs'
import { join } from 'node:path'
import { expect, test } from './test'
import { STATE } from './seed'

const BIN = join(import.meta.dirname, '../..', process.env.CARGO_TARGET_DIR ?? 'target', 'debug/sentinel-simdevice')
const CA = join(STATE, 'directory-ca.pem')
const PORT = 3636

let directory: ChildProcess
test.beforeAll(async () => {
  rmSync(CA, { force: true })
  directory = spawn(BIN, ['directory', `127.0.0.1:${PORT}`, CA], { stdio: ['ignore', 'pipe', 'inherit'] })
  await new Promise((on, off) => {
    directory.stdout?.once('data', on)
    directory.once('exit', () => off(new Error('the directory did not start')))
  })
})
test.afterAll(() => directory.kill())

// Among the last: it adds an account, and others count them.
test('people sign in with their Windows account', async ({ page, browser }) => {
  test.slow()
  await page.goto('/admin/auth')
  const card = page.getByRole('region', { name: 'Active Directory' })
  const save = page.getByRole('button', { name: 'Save', exact: true })
  await expect(card.getByRole('button', { name: 'Test' })).toBeDisabled()
  await expect(card.getByRole('button', { name: 'Add group or person' })).toBeDisabled()
  await expect(card.getByText('Nobody yet.')).toBeVisible()

  // Only the encrypted port is spoken to.
  const servers = card.getByLabel('Domain controllers, tried in order')
  await servers.fill('localhost:389')
  await save.click()
  await expect(servers).toHaveAttribute('aria-invalid', 'true')
  await servers.fill(`localhost:${PORT}`)
  await card.getByLabel('Account to look people up with').fill('svc-sentinel@example.org')
  await card.getByRole('textbox', { name: 'Its password' }).fill('look-only')
  await save.click()
  await expect(page.getByText('Settings saved')).toBeVisible()

  // Without the certificate of its authority the server is not trusted.
  const testing = page.getByRole('dialog', { name: 'Test Active Directory' })
  await card.getByRole('button', { name: 'Test' }).click()
  await testing.getByRole('button', { name: 'Test the servers' }).click()
  await expect(testing.getByRole('region', { name: 'Domain controllers' })).toContainText('certificate')
  await expect(testing.getByText('works')).toHaveCount(0)
  await testing.getByRole('button', { name: 'Close' }).last().click()
  await card.getByLabel('Certificate of your certificate authority').fill(readFileSync(CA, 'utf8'))
  await card.getByRole('checkbox', { name: 'Let people sign in with their Windows account' }).check()
  await save.click()
  await expect(save).toBeDisabled()

  // Domain Admins cannot be given anything, a group of the team's own can.
  await card.getByRole('button', { name: 'Add group or person' }).click()
  const dialog = page.getByRole('dialog', { name: 'Add a group or person' })
  await dialog.getByLabel('Name of the group or person').fill('domain')
  const found = dialog.getByRole('list', { name: 'Found in Active Directory' })
  await expect(found.getByRole('button', { name: /Domain Admins/ })).toBeDisabled()
  await dialog.getByLabel('Name of the group or person').fill('sentinel-n')
  await found.getByRole('button', { name: /Sentinel-Network/ }).click()
  await dialog.getByRole('checkbox', { name: 'Operator' }).check()
  await dialog.getByRole('button', { name: 'Add', exact: true }).click()
  await expect(dialog).toBeHidden()
  const row = card.getByRole('row', { name: /Sentinel-Network/ })
  await expect(row).toContainText('Operator')
  await expect(row).toContainText('Every site')
  await card.getByRole('button', { name: 'Sync now' }).click()
  await expect(card.getByText(/Up to date/)).toBeVisible()
  await expect(row).toContainText('1 person')

  // Who would get in, before they try.
  await card.getByRole('button', { name: 'Test' }).click()
  await testing.getByRole('button', { name: 'Test the servers' }).click()
  await expect(testing.getByText('works')).toBeVisible()
  await testing.getByLabel('Would this person get in?').fill('jrivera')
  await testing.getByRole('button', { name: 'Look' }).click()
  await expect(testing.getByText('Gets in through Sentinel-Network')).toBeVisible()
  await testing.getByLabel('Would this person get in?').fill('kosei')
  await testing.getByRole('button', { name: 'Look' }).click()
  await expect(testing.getByText('Kofi Osei')).toBeVisible()
  await expect(testing.getByText('Gets in through')).toHaveCount(0)
  await testing.getByRole('button', { name: 'Close' }).last().click()

  // The Windows password lets them in as far as Sentinel's own second step.
  const theirs = await browser.newContext({ storageState: { cookies: [], origins: [] } })
  const other = await theirs.newPage()
  await other.goto('/login')
  await other.getByLabel('Username').fill('EXAMPLE\\jrivera')
  await other.getByLabel('Password', { exact: true }).fill('jrivera-password')
  await other.getByRole('button', { name: 'Sign in', exact: true }).click()
  await expect(other.getByText(/second step/i).first()).toBeVisible()
  await theirs.close()

  await page.goto('/admin/users')
  await expect(page.getByRole('row', { name: /Jordan Rivera/ })).toContainText('Active Directory')

  // Off again: other tests use the same server.
  await page.goto('/admin/auth')
  await row.getByRole('button', { name: 'Edit Sentinel-Network' }).click()
  const edit = page.getByRole('dialog')
  await edit.getByRole('button', { name: 'Remove…' }).click()
  await edit.getByRole('button', { name: 'Remove group' }).click()
  await expect(card.getByText('Nobody yet.')).toBeVisible()
  await card.getByRole('checkbox', { name: 'Let people sign in with their Windows account' }).uncheck()
  await save.click()
  await expect(save).toBeDisabled()
  await expect(card.getByText('Off', { exact: true })).toBeVisible()
})
