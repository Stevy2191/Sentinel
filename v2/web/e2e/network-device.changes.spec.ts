import { expect, test } from './test'

const FOUND = {
  ok: true,
  message: 'It answers over SNMP.',
  address: '10.20.0.77:161',
  tried: [],
  suggested_name: 'hq-dist-07',
  kind: 'network',
  role: null,
  profile: { id: 'generic', name: 'Any SNMP device' },
  facts: { vendor: 'Example', model: 'ES-26', os: 'ExampleOS', version: '2.4.1', serial: 'EX0007', name: 'hq-dist-07', location: null, contact: null },
  description: 'Example switch',
  uptime_seconds: 900_000,
  offers: [
    { name: 'SNMP answers', params: { part: 'answers' }, recommend: 'watch', now: 'It answers.', state: 'ok', value: null, unit: '' },
    { name: 'CPU', params: { part: 'health', metric: 'cpu_pct', instance: '' }, recommend: 'watch', now: '14 %', state: 'ok', value: 14, unit: '%' },
    { name: 'Memory', params: { part: 'health', metric: 'memory_pct', instance: '' }, recommend: 'graph', now: '41 %', state: 'ok', value: 41, unit: '%' },
    ...['1', '2', '3', '4', '5'].map((n) => ({ name: `Temp ${n}`, params: { part: 'health', metric: 'temperature', instance: `Temp ${n}` }, recommend: 'watch', now: `3${n} °C`, state: 'ok', value: 30 + Number(n), unit: 'C' })),
  ],
}

test('a switch says what it is, and is added with what was chosen', async ({ page }) => {
  // No device here: what it answers is made up, all else is real.
  let credential = { id: 0, name: '' }
  let answers = false
  await page.route('**/api/v2/devices/detect', (route) =>
    route.fulfill({ json: answers ? { ...FOUND, credential } : { ...FOUND, ok: false, message: 'No answer.', credential: null, suggested_name: null, kind: null, profile: null, offers: [], facts: {}, tried: [{ ...credential, error: 'No answer.' }] } }),
  )
  await page.goto('/config/hosts/new')
  await page.getByRole('link', { name: 'Network device' }).click()
  const address = page.getByLabel('Address or DNS name')
  await address.fill('10.20.0.77')

  // The credential is made on the spot, and saves only itself.
  await page.getByRole('button', { name: 'Add a credential' }).click()
  const dialog = page.getByRole('dialog', { name: 'New credential' })
  await dialog.getByLabel('Name').fill('dist-ro')
  await dialog.getByLabel('Kind').selectOption('SNMPv2c')
  await dialog.getByLabel('Community').fill('not-a-real-one')
  const saved = page.waitForResponse((r) => r.request().method() === 'POST' && r.url().endsWith('/credentials'))
  await dialog.getByRole('button', { name: 'Save' }).click()
  credential = (await (await saved).json()) as typeof credential
  await expect(dialog).toBeHidden()
  await expect(page.getByLabel('Read it with').locator('option:checked')).toHaveText('dist-ro')

  await address.press('Enter')
  await expect(page.getByRole('alert')).toContainText('Check that SNMP is turned on')
  answers = true
  await page.getByRole('button', { name: 'Look again' }).click()
  await expect(page.getByText('It answers to dist-ro')).toBeVisible()
  await expect(page.getByText('Example ES-26')).toBeVisible()
  const name = page.getByRole('textbox', { name: 'Name' }).last()
  await expect(name).toHaveValue('hq-dist-07')

  await expect(page.getByRole('checkbox', { name: 'SNMP answers' })).toBeDisabled()
  await expect(page.getByRole('checkbox', { name: 'CPU' })).toBeChecked()
  await expect(page.getByRole('checkbox', { name: 'Memory' })).not.toBeChecked()
  await page.getByText('5 of 5 chosen').click()
  await page.getByRole('checkbox', { name: 'All 5' }).uncheck()
  await page.getByRole('checkbox', { name: 'Temp 2' }).check()
  await expect(page.getByText('the host check and 4 services will start.')).toBeVisible()
  await page.getByRole('button', { name: 'Save', exact: true }).click()
  await expect(page.getByRole('heading', { name: 'hq-dist-07', level: 1 })).toBeVisible()
  await expect(page.getByRole('table', { name: 'Services' }).locator('tbody tr')).toHaveCount(4)
  await expect(page.getByRole('region', { name: 'About' })).toContainText('Network device')

  // It tries the credential that worked.
  await page.getByRole('tab', { name: 'Settings' }).click()
  await expect(page.getByRole('table', { name: 'Settings' }).getByRole('row', { name: /SNMP credentials/ })).toContainText('dist-ro')

  // More of it later: only what is not watched yet is offered.
  await page.getByRole('tab', { name: 'Overview' }).click()
  await page.getByRole('button', { name: 'Watch more' }).click()
  const more = page.getByRole('dialog', { name: 'Watch more of hq-dist-07' })
  await more.getByRole('button', { name: 'Find out what it is' }).click()
  await expect(more.getByRole('checkbox', { name: 'CPU' })).toBeHidden()
  await more.getByRole('checkbox', { name: 'Memory' }).check()
  await more.getByRole('button', { name: 'Add 1 service' }).click()
  await expect(more).toBeHidden()
  await expect(page.getByRole('table', { name: 'Services' }).locator('tbody tr')).toHaveCount(5)

  await page.getByRole('button', { name: 'More', exact: true }).click()
  await page.getByRole('button', { name: 'Delete…' }).click()
  await page.getByRole('dialog').getByRole('button', { name: /^Delete/ }).click()
  await expect(page.getByRole('heading', { name: 'Hosts', level: 1 })).toBeVisible()
})
