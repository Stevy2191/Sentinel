import { expect, test } from './test'

test('a device is added with its checks', async ({ page }) => {
  await page.goto('/hosts')
  await page.getByRole('link', { name: 'Add device' }).last().click()
  await expect(page.getByRole('heading', { name: 'Add device', level: 1 })).toBeVisible()
  const name = page.getByLabel('Name', { exact: false }).nth(1)
  const checks = page.getByRole('list', { name: 'Checks' })

  // A link leaves the host; the checks that need a name appear with it.
  await expect(checks.getByRole('checkbox', { name: 'Domain expiry' })).toBeHidden()
  await page.getByLabel('Address or DNS name').fill('https://nas-01.example.org/login')
  await expect(name).toHaveValue('nas-01')
  await expect(checks.getByRole('checkbox', { name: 'Domain expiry' })).toBeVisible()
  await expect(checks.getByRole('checkbox', { name: 'Ping speed and loss' })).toBeChecked()

  // Leaving asks first.
  await page.getByRole('link', { name: 'Services', exact: true }).click()
  await page.getByRole('button', { name: 'Keep editing' }).click()

  await checks.getByText('SSH', { exact: true }).click()
  await page.getByRole('button', { name: 'Settings of SSH' }).click()
  const ssh = page.getByRole('group', { name: 'SSH settings' })
  await ssh.getByLabel('Port', { exact: false }).first().fill('99999')
  await page.getByRole('button', { name: 'Add another check' }).click()
  await page.getByRole('button', { name: /^Push/ }).click()
  await expect(page.getByText('the host check and 3 services will start.')).toBeVisible()
  await page.getByRole('button', { name: 'Save device' }).click()
  await expect(page.getByText('Look at the settings of SSH. Nothing was added yet.')).toBeVisible()
  await expect(ssh.getByLabel('Port', { exact: false }).first()).toHaveAttribute('aria-invalid', 'true')
  await ssh.getByLabel('Port', { exact: false }).first().fill('22')
  await page.getByLabel('Folder').selectOption({ label: 'Annex' })
  await page.getByRole('button', { name: 'Save device' }).click()

  const dialog = page.getByRole('dialog')
  await expect(dialog.locator('code')).toHaveText(/\/api\/v2\/push\/sntp_/)
  await dialog.getByRole('button', { name: 'Done' }).click()
  await expect(page.getByRole('heading', { name: 'nas-01', level: 1 })).toBeVisible()
  await expect(page.getByRole('table', { name: 'Services' }).locator('tbody tr')).toHaveCount(3)

  // The next one keeps the choices.
  await page.goto('/config/hosts/new')
  await page.getByLabel('Address or DNS name').fill('10.20.63.50')
  await name.fill('nas-01')
  await page.getByRole('button', { name: 'Save and add another' }).click()
  await expect(page.getByText('Another host already has this name.')).toBeVisible()
  await name.fill('nas-02')
  await page.getByRole('button', { name: 'Save and add another' }).click()
  await expect(page.getByText('nas-02 was added')).toBeVisible()
  await expect(page.getByLabel('Address or DNS name')).toHaveValue('')

  for (const host of ['nas-01', 'nas-02']) {
    await page.goto(`/hosts?q=${host}`)
    await page.getByRole('link', { name: host, exact: true }).click()
    await page.getByRole('button', { name: 'More' }).click()
    await page.getByRole('button', { name: 'Delete…' }).click()
    await dialog.getByRole('button', { name: 'Delete host' }).click()
    await expect(page).toHaveURL(/\/hosts$/)
  }
})
