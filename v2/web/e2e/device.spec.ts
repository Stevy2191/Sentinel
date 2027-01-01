import { expect, test } from './test'

test('the page of a switch shows its health and its ports', async ({ page }) => {
  await page.goto('/hosts?q=core-sw-02')
  await page.getByRole('link', { name: 'core-sw-02', exact: true }).first().click()
  await expect(page.getByText('Ubiquiti ES-24-250W · ExampleOS 2.4.1').first()).toBeVisible()
  await expect(page.getByRole('term').filter({ hasText: 'Temperature' })).toBeVisible()
  await expect(page.getByText('Temp 1, 24 h high 41 °C')).toBeVisible()
  const top = page.getByRole('table', { name: 'Busiest ports' })
  await expect(top.locator('tbody tr').first()).toContainText('Uplink to core-sw-01')
  await expect(top.locator('tbody tr').first()).toContainText('6.2 Gb/s')

  await page.getByRole('button', { name: 'All interfaces' }).click()
  const ports = page.getByRole('table', { name: 'Interfaces' })
  await expect(ports.locator('tbody tr:has(td)')).toHaveCount(27)
  await page.getByLabel('Show').selectOption('Ports, VLANs and tunnels')
  await expect(ports.locator('tbody tr:has(td)')).toHaveCount(28)
  await page.getByRole('combobox', { name: 'State' }).selectOption('Turned off')
  await expect(ports.locator('tbody tr:has(td)')).toHaveCount(1)
  await page.getByRole('combobox', { name: 'State' }).selectOption('Any')
  await page.getByRole('searchbox', { name: 'Search' }).fill('camera')
  await ports.getByText('0/2', { exact: true }).click()
  await expect(page.getByRole('heading', { name: '0/2', level: 1 })).toBeVisible()
  await expect(page.getByText('Camera recorder · on core-sw-02 · 1 Gb/s · full duplex')).toBeVisible()
  const traffic = page.getByRole('region', { name: 'Traffic', exact: true })
  await expect(traffic.getByRole('img')).toHaveAttribute('aria-label', /^0\/2: 0\/2 in between/)
  await traffic.getByLabel('Show').selectOption('Errors and discards')
  await expect(traffic.getByText(/^Errors in: average 0\.\d\/s/)).toBeVisible()
  // Back to the list as it was.
  await page.goBack()
  await expect(page.getByRole('searchbox', { name: 'Search' })).toHaveValue('camera')
  await expect(ports.locator('tbody tr:has(td)')).toHaveCount(1)
})

test('a port has its traffic by month, alone and with others', async ({ page }) => {
  await page.goto('/hosts?q=core-sw-02')
  await page.getByRole('link', { name: 'core-sw-02', exact: true }).first().click()
  await page.getByRole('tab', { name: /^Interfaces/ }).click()
  const ports = page.getByRole('table', { name: 'Interfaces' })
  await ports.getByRole('checkbox', { name: 'Select 0/25', exact: true }).check()
  await ports.getByRole('checkbox', { name: 'Select 0/1', exact: true }).check()
  await page.getByRole('button', { name: 'Traffic by month' }).click()
  const both = page.getByRole('dialog', { name: 'Traffic by month' })
  await expect(both.getByText('0/1, 0/25, added up')).toBeVisible()
  await expect(both.getByRole('row').nth(1)).toContainText('Gb/s')
  await page.keyboard.press('Escape')

  await ports.getByRole('link', { name: '0/25', exact: true }).click()
  const months = page.getByRole('table', { name: 'Traffic by month' })
  // 24 days are in two months, unless this one is nearly over.
  // Months begin in the time zone that seed.ts sets.
  await expect(months.getByRole('row').nth(1)).toContainText(new Date().toLocaleDateString('en-US', { month: 'long', timeZone: 'America/Chicago' }))
  await expect(page.getByText(/^95th percentile, /).first()).toBeVisible()
  // Its neighbor and its bundle are links.
  const details = page.getByRole('region', { name: 'Details' })
  await expect(details.getByRole('link', { name: 'core-sw-01' })).toBeVisible()
  await details.getByRole('link', { name: '3/1' }).click()
  await expect(details.getByRole('link', { name: '0/26' })).toBeVisible()
})

test('a port tells of its optic and of the power it gives', async ({ page }) => {
  await page.goto('/hosts?q=core-sw-02')
  await page.getByRole('link', { name: 'core-sw-02', exact: true }).first().click()
  await page.getByRole('tab', { name: /^Interfaces/ }).click()
  const ports = page.getByRole('table', { name: 'Interfaces' })
  await expect(ports.getByRole('row').filter({ has: page.getByRole('link', { name: '0/3', exact: true }) })).toContainText('5.3 W')
  await ports.getByRole('link', { name: '0/3', exact: true }).click()
  await expect(page.getByRole('region', { name: 'Details' })).toContainText('Power over EthernetOn, 5.3 W')
  await expect(page.getByRole('region', { name: 'Optic' })).toHaveCount(0)
  await page.goBack()

  await ports.getByRole('link', { name: '0/26', exact: true }).click()
  const optic = page.getByRole('region', { name: 'Optic', exact: true })
  await expect(optic).toContainText('-17.3 dBm')
  await expect(optic).toContainText('Fine from -14.4 dBm to 0.5 dBm')
  await page.getByRole('region', { name: 'Traffic', exact: true }).getByLabel('Show').selectOption('Light of the optic')
  await expect(page.getByRole('region', { name: 'Light of the optic' }).getByText(/^Light in: average -\d/)).toBeVisible()
})

test('a host saved as another type is offered the right one', async ({ page }) => {
  await page.route(/\/api\/v2\/hosts\/\d+\/device$/, async (route) => {
    const reply = await route.fetch()
    const body = (await reply.json()) as { device: object }
    await route.fulfill({ json: { ...body, device: { ...body.device, kind: 'ups' } } })
  })
  let sent: Record<string, unknown> = {}
  await page.route(/\/api\/v2\/hosts\/\d+$/, async (route) => {
    if (route.request().method() !== 'PUT') return route.fallback()
    sent = route.request().postDataJSON() as Record<string, unknown>
    await route.fulfill({ json: {} })
  })
  await page.goto('/hosts?q=core-sw-02')
  await page.getByRole('link', { name: 'core-sw-02', exact: true }).first().click()
  const offer = page.getByRole('group', { name: 'Type of this host' })
  await expect(offer).toContainText('This is a UPS, but its type is Network device.')
  await offer.getByRole('button', { name: 'Change to UPS' }).click()
  await expect(page.getByText('Type changed')).toBeVisible()
  expect(sent).toMatchObject({ kind: 'ups', name: 'core-sw-02' })

  // Its owner knows better, and is not asked again.
  await offer.getByRole('button', { name: 'Keep it' }).click()
  await expect(offer).toBeHidden()
  await page.reload()
  await expect(page.getByRole('heading', { name: 'core-sw-02', level: 1 })).toBeVisible()
  await expect(page.getByText('ES-24-250W').first()).toBeVisible()
  await expect(offer).toBeHidden()
})

test('the parts of a device and what changed of them', async ({ page }) => {
  await page.goto('/hosts?q=core-sw-02')
  await page.getByRole('link', { name: 'core-sw-02', exact: true }).first().click()
  await page.getByRole('tab', { name: 'Inventory' }).click()
  const parts = page.getByRole('table', { name: 'Hardware' })
  await expect(parts.locator('tbody tr')).toHaveCount(4)
  await expect(parts.getByRole('row').filter({ hasText: 'EX0101' })).toContainText('Power supply')
  await expect(parts.getByRole('row').filter({ hasText: '0/26' })).toContainText('Gone since')
  const changes = page.getByRole('table', { name: 'Changes of the device' })
  await expect(changes.locator('tbody tr').first()).toContainText('Not there')
  await expect(changes.locator('tbody tr').nth(1)).toHaveText(/Software version2\.3\.92\.4\.1$/)
  const file = page.waitForEvent('download')
  await page.getByRole('button', { name: 'Export CSV' }).click()
  expect((await file).suggestedFilename()).toBe('core-sw-02-inventory.csv')
})
