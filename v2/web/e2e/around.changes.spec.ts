import { sql } from './seed'
import { expect, test } from './test'

const FOUND = {
  ok: true,
  message: 'It answers over SNMP.',
  address: '10.20.96.11:161',
  tried: [],
  suggested_name: 'near-sw-01',
  kind: 'network',
  role: null,
  profile: { id: 'generic', name: 'Any SNMP device' },
  facts: { vendor: 'Example', model: 'ES-26', os: null, version: null, serial: null, name: 'near-sw-01', location: null, contact: null },
  description: 'Example switch',
  uptime_seconds: 900_000,
  offers: [{ name: 'SNMP answers', params: { part: 'answers' }, recommend: 'watch', now: 'It answers.', state: 'ok', value: null, unit: '' }],
}

test('a switch is added together with how it is connected', async ({ page }) => {
  sql(`INSERT INTO hosts (folder_id, name, address, kind) SELECT 1, v.name, v.address::inet, 'network'
       FROM (VALUES ('near-core-01', '10.20.96.1'), ('near-sw-02', '10.20.96.12'), ('near-ap-01', '10.20.96.21')) v (name, address);`)
  await page.goto('/hosts')
  const found = await page.request.get('/api/v2/status/hosts?q=near-')
  const hosts = ((await found.json()) as { items: Array<{ id: number; name: string }> }).items
  const id = (name: string) => hosts.find((h) => h.name === name)?.id ?? null
  // No device here: what it answers is made up, all else is real.
  const line = (name: string, kind: string, port: string, side: string | null) => ({ host_id: id(name), name, kind, address: id(name) ? null : '10.20.96.22', ports: [port], side, set: false })
  const near = [line('near-core-01', 'switch', '0/48', null), line('near-sw-02', 'switch', '0/1', null), line('near-ap-01', 'access_point', '0/12', 'behind'), line('near-ap-02', 'access_point', '0/13', 'behind')]
  let credential = { id: 0, name: '' }
  await page.route('**/api/v2/devices/detect', (route) => route.fulfill({ json: route.request().postDataJSON().address === '10.20.96.11' ? { ...FOUND, credential } : { ...FOUND, ok: false, offers: [], credential: null, kind: null } }))
  await page.route('**/api/v2/devices/around', (route) => route.fulfill({ json: { first: false, near } }))
  const made = await page.request.post('/api/v2/credentials', { data: { name: 'near-ro', kind: 'snmp_v2c', community: 'not-a-real-one', folders: [1] }, headers: { Origin: new URL(page.url()).origin } })
  expect(made.ok(), await made.text()).toBe(true)
  credential = (await made.json()) as typeof credential

  await page.goto('/config/hosts/new?what=network')
  await page.getByLabel('Address or DNS name').fill('10.20.96.11')
  // Nobody looked yet: it is shown before anything is added.
  await page.getByRole('textbox', { name: 'Name' }).last().fill('near-sw-01')
  const save = page.getByRole('button', { name: 'Save', exact: true })
  await save.click()
  const table = page.getByRole('table', { name: 'How it is connected' })
  await expect(table.locator('tbody tr')).toHaveCount(4)
  const side = (name: string, which: string) => page.getByRole('group', { name: `Where ${name} is` }).getByRole('button', { name: which })
  await expect(side('near-sw-02', 'Behind it')).toHaveAttribute('aria-pressed', 'false')
  await expect(page.getByText('1 connection is set.')).toBeVisible()
  await side('near-core-01', 'Reached through').click()
  await expect(side('near-sw-02', 'Behind it')).toHaveAttribute('aria-pressed', 'true')
  await expect(page.getByText('3 connections are set.')).toBeVisible()
  await page.getByRole('checkbox', { name: 'Add near-ap-02 too' }).check()
  await save.click()

  const more = page.getByRole('dialog', { name: 'Add 1 host' })
  await more.getByRole('button', { name: 'Add 1 host' }).click()
  await expect(page.getByRole('heading', { name: 'near-sw-01', level: 1 })).toBeVisible()
  const place = page.getByRole('region', { name: 'Place in the network' })
  for (const name of ['near-core-01', 'near-sw-02', 'near-ap-01', 'near-ap-02']) await expect(place.getByRole('link', { name })).toBeVisible()
  await expect(place).toContainText('Found by Sentinel')

  // Changed later, on its page: it is the first device there after all.
  await place.getByRole('button', { name: 'How it is connected' }).click()
  const dialog = page.getByRole('dialog', { name: 'How is near-sw-01 connected?' })
  await expect(side('near-core-01', 'Reached through')).toHaveAttribute('aria-pressed', 'true')
  await dialog.getByRole('checkbox', { name: /^This is the first device/ }).check()
  await side('near-core-01', 'Behind it').click()
  await dialog.getByRole('button', { name: 'Save 4 connections' }).click()
  await expect(dialog).toBeHidden()
  await expect(place).toContainText('Directly')
  await place.getByRole('button', { name: 'How it is connected' }).click()
  await expect(dialog.getByRole('checkbox', { name: /^This is the first device/ })).toBeChecked()
})
