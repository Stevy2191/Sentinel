const shot = (page: import('@playwright/test').Page, name: string) => (process.env.SHOTS ? page.screenshot({ path: `${process.env.SHOTS}/${name}.png` }) : undefined)
import { expect, test } from './test'

const EMPTY = 'The device answers, but gives no data. Check its SNMP view there: it decides what this sign-in may read.'

const FOUND = {
  ok: true,
  answered: true,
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
  let empty = false
  await page.route('**/api/v2/devices/detect', (route) =>
    route.fulfill({ json: answers ? { ...FOUND, credential } : { ...FOUND, ok: false, answered: empty, message: empty ? EMPTY : 'No answer.', credential: null, suggested_name: null, kind: null, profile: null, offers: [], facts: {}, tried: [{ ...credential, error: empty ? EMPTY : 'No answer.' }] } }),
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
  // It takes the credential and gives nothing: the hints for silence would mislead.
  empty = true
  await page.getByRole('button', { name: 'Look again' }).click()
  await expect(page.getByRole('alert')).toHaveText(EMPTY)
  await expect(page.getByText('It answers to')).toBeHidden()
  await shot(page, 'no-data')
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

test('changing the folder keeps what was found, and saving looks first', async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 860 })
  let credential = { id: 0, name: '' }
  let answers = true
  await page.route('**/api/v2/devices/detect', (route) =>
    route.fulfill({ json: answers ? { ...FOUND, kind: 'ups', suggested_name: 'hq-ups-07', credential } : { ...FOUND, ok: false, message: 'No answer.', credential: null, suggested_name: null, kind: null, profile: null, offers: [], facts: {} } }),
  )
  await page.goto('/config/hosts/new?what=ups')
  await page.getByLabel('Address or DNS name').fill('10.20.0.78')
  await page.getByRole('button', { name: 'Add a credential' }).click()
  const dialog = page.getByRole('dialog', { name: 'New credential' })
  await dialog.getByLabel('Name').fill('ups-ro')
  await dialog.getByLabel('Kind').selectOption('SNMPv2c')
  await dialog.getByLabel('Community').fill('not-a-real-one')
  // Not a password to a password manager.
  await expect(dialog.getByLabel('Community')).toHaveAttribute('type', 'text')
  await expect(dialog.getByLabel('Community')).toHaveCSS('-webkit-text-security', 'disc')
  // The whole list shows, and the dialog does not scroll for it.
  await dialog.getByRole('button', { name: 'All hosts' }).click()
  const list = page.getByRole('dialog', { name: 'Folders and sites' })
  await expect(list).toBeInViewport({ ratio: 1 })
  expect(await dialog.evaluate((d) => [...d.querySelectorAll('.overflow-y-auto')].filter((e) => !e.matches('[popover] *, [popover]') && e.scrollHeight > e.clientHeight).length)).toBe(0)
  await page.keyboard.press('Escape')
  await expect(list).toBeHidden()
  await expect(dialog).toBeVisible()
  const saved = page.waitForResponse((r) => r.request().method() === 'POST' && r.url().endsWith('/credentials'))
  await dialog.getByRole('button', { name: 'Save' }).click()
  credential = (await (await saved).json()) as typeof credential

  await page.getByRole('button', { name: 'Find out what it is' }).click()
  await expect(page.getByText('It answers to ups-ro')).toBeVisible()
  await page.getByLabel('Site', { exact: true }).selectOption({ index: 1 })
  await expect(page.getByText('It answers to ups-ro')).toBeVisible()
  await expect(page.getByRole('checkbox', { name: 'CPU' })).toBeChecked()

  // Nobody pressed Find out: no answer is said first.
  answers = false
  await page.getByLabel('Address or DNS name').fill('10.20.0.79')
  const name = page.getByRole('textbox', { name: 'Name' }).last()
  await name.fill('hq-ups-07')
  const save = page.getByRole('button', { name: 'Save', exact: true })
  await save.click()
  await expect(page.getByRole('alert')).toContainText('No answer.')
  await expect(page.getByText('It will not be read over SNMP.')).toBeVisible()
  // With one it is saved with the recommended checks.
  answers = true
  await page.getByLabel('Address or DNS name').fill('10.20.0.78')
  await save.click()
  await expect(page.getByRole('heading', { name: 'hq-ups-07', level: 1 })).toBeVisible()
  await expect(page.getByRole('table', { name: 'Services' })).toContainText('SNMP answers')

  await page.getByRole('button', { name: 'More', exact: true }).click()
  await page.getByRole('button', { name: 'Delete…' }).click()
  await page.getByRole('dialog').getByRole('button', { name: /^Delete/ }).last().click()
  await expect(page.getByRole('heading', { name: 'Hosts', level: 1 })).toBeVisible()
})

test('a device from Find a device can be read over SNMP right away', async ({ page }) => {
  await page.route('**/api/v2/credentials/choices*', async (route) => {
    const real = await route.fetch()
    await route.fulfill({ json: [...((await real.json()) as object[]), { id: 990, name: 'printers-ro', kind: 'snmp_v2c', allowed: 'yes' }] })
  })
  await page.route('**/api/v2/devices/detect', (route) => route.fulfill({ json: { ...FOUND, suggested_name: 'printer-annex', kind: 'printer', credential: { id: 990, name: 'printers-ro' }, offers: FOUND.offers.slice(0, 2) } }))
  await page.goto('/config/hosts/new?what=device&address=10.20.0.78&name=Annex%20printer')
  // Nothing is asked, and nothing waits, until somebody wants it.
  await expect(page.getByText('the host check and 1 service will start.')).toBeVisible()
  await expect(page.getByText('Read it over SNMP')).toBeVisible()
  await shot(page, 'add-device')
  await page.getByRole('button', { name: 'Find out what it is' }).click()
  await expect(page.getByText('It says what it is, so it is added as: Printer.')).toBeVisible()
  await expect(page.getByLabel('Name', { exact: false }).nth(1)).toHaveValue('Annex printer')
  await expect(page.getByRole('checkbox', { name: 'CPU' })).toBeChecked()
  await expect(page.getByText('the host check and 3 services will start.')).toBeVisible()
  await shot(page, 'add-device-found')
  await page.setViewportSize({ width: 390, height: 844 })
  await shot(page, 'add-device-phone')
})
