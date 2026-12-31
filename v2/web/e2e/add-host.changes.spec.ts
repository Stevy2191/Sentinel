import type { Page } from '@playwright/test'
import { expect, test } from './test'

test('a device is added with its checks', async ({ page }) => {
  await page.goto('/hosts')
  await page.getByRole('link', { name: 'Add host' }).click()
  await expect(page.getByRole('heading', { name: 'Add host', level: 1 })).toBeVisible()
  // It belongs to Hosts, in the line above the page and in the menu.
  await expect(page.getByRole('navigation', { name: 'Where you are' })).toHaveText('Monitor / Hosts / Add host')
  await expect(page.getByRole('navigation', { name: 'Pages' }).getByRole('link', { name: 'Hosts' })).toHaveAttribute('aria-current', 'page')
  await page.getByRole('link', { name: 'Device on the network' }).click()
  await expect(page.getByRole('heading', { name: 'Add a device', level: 1 })).toBeVisible()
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
  await page.getByRole('link', { name: 'Monitor something else' }).click()
  await page.getByRole('button', { name: 'Keep editing' }).click()

  await checks.getByText('SSH', { exact: true }).click()
  await page.getByRole('button', { name: 'Settings of SSH' }).click()
  const ssh = page.getByRole('group', { name: 'SSH settings' })
  await ssh.getByLabel('Port', { exact: false }).first().fill('99999')
  await page.getByRole('button', { name: 'Add another check' }).click()
  await page.getByRole('button', { name: /^Push/ }).click()
  await expect(page.getByText('the host check and 3 services will start.')).toBeVisible()
  await page.getByRole('button', { name: 'Save', exact: true }).click()
  await expect(page.getByText('Look at the settings of SSH. Nothing was added yet.')).toBeVisible()
  await expect(ssh.getByLabel('Port', { exact: false }).first()).toHaveAttribute('aria-invalid', 'true')
  await ssh.getByLabel('Port', { exact: false }).first().fill('22')
  await page.getByLabel('Site', { exact: true }).selectOption({ label: 'Annex' })
  await page.getByRole('button', { name: 'Save', exact: true }).click()

  const dialog = page.getByRole('dialog')
  await expect(dialog.locator('code')).toHaveText(/\/api\/v2\/push\/sntp_/)
  await dialog.getByRole('button', { name: 'Done' }).click()
  await expect(page.getByRole('heading', { name: 'nas-01', level: 1 })).toBeVisible()
  await expect(page.getByRole('table', { name: 'Services' }).locator('tbody tr')).toHaveCount(3)

  // The next one keeps the choices.
  await page.goto('/config/hosts/new?what=device')
  await page.getByLabel('Address or DNS name').fill('10.20.63.50')
  await name.fill('nas-01')
  await page.getByRole('button', { name: 'Save and add another' }).click()
  await expect(page.getByText('Another host already has this name.')).toBeVisible()
  await name.fill('nas-02')
  await page.getByRole('button', { name: 'Save and add another' }).click()
  await expect(page.getByText('nas-02 was added')).toBeVisible()
  await expect(page.getByLabel('Address or DNS name')).toHaveValue('')

  for (const host of ['nas-01', 'nas-02']) await remove(page, host)
})

test('a domain needs only its name', async ({ page }) => {
  await page.goto('/config/hosts/new')
  await page.getByRole('link', { name: 'Domain name' }).click()
  await expect(page.getByLabel('It is up when')).toBeHidden()
  await page.getByRole('textbox', { name: 'Domain' }).fill('https://www.example.co.uk/')
  await expect(page.getByText('1 service will start.')).toBeVisible()
  const sent = page.waitForRequest((r) => r.method() === 'POST' && r.url().endsWith('/hosts'))
  await page.getByRole('button', { name: 'Save', exact: true }).click()
  expect((await sent).postDataJSON()).toMatchObject({
    name: 'example.co.uk',
    dns_name: 'www.example.co.uk',
    check_mode: 'none',
    services: [{ kind: 'domain', name: 'Domain expiry', params: { domain: 'example.co.uk' } }],
  })
  await expect(page.getByRole('heading', { name: 'example.co.uk', level: 1 })).toBeVisible()

  // Its page offers what fits a domain, and nothing for devices.
  await expect(page.getByRole('button', { name: 'Check now' })).toBeVisible()
  const tools = page.getByRole('main').getByRole('button', { name: 'Tools', exact: true })
  await expect(tools).toBeHidden()
  await expect(page.getByRole('region', { name: 'About' })).toContainText('Domain name')
  await page.getByRole('button', { name: 'More', exact: true }).click()
  await page.getByRole('button', { name: 'Edit…' }).click()
  const dialog = page.getByRole('dialog')
  await expect(dialog.getByLabel('IP address')).toBeHidden()
  await dialog.getByLabel('Type').selectOption({ label: 'Device on the network' })
  await expect(dialog.getByLabel('IP address')).toBeVisible()
  await dialog.getByRole('button', { name: 'Save' }).click()
  await tools.click()
  await expect(page.getByRole('link', { name: 'Open SSH' })).toBeVisible()
  await page.keyboard.press('Escape')

  // A service is changed and deleted from its row.
  const services = page.getByRole('table', { name: 'Services' })
  await services.getByRole('button', { name: 'Edit Domain expiry' }).click()
  await expect(dialog.getByLabel('Domain', { exact: true })).toHaveValue('example.co.uk')
  await dialog.getByLabel('Name', { exact: false }).first().fill('Renewal')
  await dialog.getByRole('button', { name: 'Save' }).click()
  await expect(dialog).toBeHidden()
  await page.getByRole('tab', { name: 'Services' }).click()
  await services.getByRole('button', { name: 'Delete Renewal' }).click()
  await dialog.getByRole('button', { name: 'Delete service' }).click()
  await expect(page.getByText('No services yet')).toBeVisible()
  await remove(page, 'example.co.uk')
})

test('a website is refused at its address, then added with its certificate', async ({ page }) => {
  await page.goto('/config/hosts/new?what=website')
  const address = page.getByLabel('Web address')
  await address.fill('not a site')
  await page.getByLabel('Name', { exact: false }).first().fill('shop')
  await page.getByRole('button', { name: 'Save', exact: true }).click()
  await expect(address).toHaveAttribute('aria-invalid', 'true')
  await address.fill('shop.example.org:8443')
  await page.getByRole('button', { name: 'Settings of Certificate' }).click()
  await expect(page.getByRole('group', { name: 'Certificate settings' }).getByLabel('Port')).toHaveValue('8443')
  await page.getByRole('button', { name: 'Save', exact: true }).click()
  await expect(page.getByRole('heading', { name: 'shop', level: 1 })).toBeVisible()
  await expect(page.getByRole('table', { name: 'Services' }).locator('tbody tr')).toHaveCount(2)
  await expect(page.getByRole('link', { name: 'Open website' })).toHaveAttribute('href', 'https://shop.example.org:8443/')
  await remove(page, 'shop')
})

test('a job, a port, a certificate and a DNS record are added', async ({ page }) => {
  // Four hosts, each added and deleted again: 14 to 18 seconds where CI runs.
  test.slow()
  const save = page.getByRole('button', { name: 'Save', exact: true })
  await page.goto('/config/hosts/new?what=job')
  await page.getByLabel('Name', { exact: false }).first().fill('nightly-backup')
  await save.click()
  await expect(page.getByRole('dialog').locator('code')).toHaveText(/\/api\/v2\/push\/sntp_/)
  await page.getByRole('dialog').getByRole('button', { name: 'Done' }).click()
  await expect(page.getByRole('heading', { name: 'nightly-backup', level: 1 })).toBeVisible()
  await expect(page.getByRole('button', { name: 'Check now' })).toBeHidden()

  await page.goto('/config/hosts/new?what=port')
  await page.getByLabel('Address or DNS name').fill('mail-07.example.org')
  await page.getByRole('textbox', { name: 'Port' }).fill('25')
  await save.click()
  await expect(page.getByRole('heading', { name: 'mail-07', level: 1 })).toBeVisible()
  await expect(page.getByRole('table', { name: 'Services' })).toContainText('Port 25')

  await page.goto('/config/hosts/new?what=certificate')
  await page.getByLabel('Address or DNS name').fill('ldap-07.example.org')
  await save.click()
  await expect(page.getByRole('heading', { name: 'ldap-07.example.org', level: 1 })).toBeVisible()

  await page.goto('/config/hosts/new?what=dns')
  await page.getByLabel('Name to look up').fill('_dmarc.example.org')
  await page.getByLabel('Record', { exact: true }).selectOption('TXT')
  await save.click()
  await expect(page.getByRole('heading', { name: '_dmarc.example.org', level: 1 })).toBeVisible()

  for (const host of ['nightly-backup', 'mail-07', 'ldap-07.example.org', '_dmarc.example.org']) await remove(page, host)
})

test('a check on offer is not added twice', async ({ page }) => {
  await page.goto('/config/hosts/new?what=device')
  const checks = page.getByRole('list', { name: 'Checks' })
  await page.getByRole('button', { name: 'Add another check' }).click()
  await page.getByRole('button', { name: /^Domain expiry/ }).click()
  await expect(checks.getByRole('checkbox', { name: 'Domain expiry', exact: true })).toBeChecked()
  await expect(checks).not.toContainText('Domain expiry 2')
  // Its row takes the name it is given.
  await page.getByRole('group', { name: 'Domain expiry settings' }).getByLabel('Name', { exact: false }).fill('Our domain')
  await expect(checks.getByRole('checkbox', { name: 'Our domain' })).toBeChecked()
})

async function remove(page: Page, host: string) {
  await page.goto(`/hosts?q=${host}`)
  await page.getByRole('link', { name: host, exact: true }).click()
  await page.getByRole('button', { name: 'More', exact: true }).click()
  await page.getByRole('button', { name: 'Delete…' }).click()
  await page.getByRole('dialog').getByRole('button', { name: 'Delete host' }).click()
  await expect(page).toHaveURL(/\/hosts$/)
}
