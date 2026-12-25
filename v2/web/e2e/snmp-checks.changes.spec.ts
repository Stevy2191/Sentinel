import { expect, test } from './test'

const MIB = `EXAMPLE-COOLER-MIB DEFINITIONS ::= BEGIN
IMPORTS OBJECT-TYPE, NOTIFICATION-TYPE, Integer32, enterprises FROM SNMPv2-SMI;
exCooler OBJECT IDENTIFIER ::= { enterprises 32473 9 }
exCoolerTemperature OBJECT-TYPE
    SYNTAX Integer32 UNITS "0.1 degrees Celsius" MAX-ACCESS read-only STATUS current
    DESCRIPTION "How cold it is." ::= { exCooler 2 }
exCoolerHot NOTIFICATION-TYPE STATUS current DESCRIPTION "It is too warm." ::= { exCooler 7 }
END
`

const check = (symbol: string, n: number, more: object) => ({ oid: `1.3.6.1.4.1.32473.9.${n}.0`, symbol, name: symbol.replace('exCooler', ''), unit: '', scale: null, label: null, states: [], usual: false, thresholds: null, recommend: 'offer', ...more })
const now = (value: string, kind = 'number') => [{ oid: '1', name: 'x', value, unit: '', kind }]
const answer = (c: ReturnType<typeof check>, value: string, more: object = {}) => ({ oid: c.oid, symbol: c.symbol, description: '', table: false, rows: 1, now: now(value), useful: false, not_a_check: null, check: c, ...more })
const LOOK = {
  ok: true,
  message: 'ups-hq-b has 3 of the 3 values.',
  profile: null,
  asked: 3,
  more: false,
  values: [
    answer(check('exCoolerTemperature', 2, { unit: 'C', scale: 0.1 }), '213', { useful: true }),
    answer(
      check('exCoolerMode', 1, {
        states: [
          { value: 1, word: 'cooling', state: null },
          { value: 2, word: 'failed', state: 'critical' },
        ],
      }),
      'cooling',
    ),
    answer(check('exCoolerStarts', 3, {}), '991', { now: now('991', 'counter'), not_a_check: 'It only counts up, so there is no value to compare.' }),
  ],
}

test('a MIB file becomes checks on the devices of a model', async ({ page }) => {
  // The demo has no device that answers: what one would say is made up here.
  const sent: Record<string, unknown[]> = {}
  const say = (url: string, method: string, body: (n: number) => { status?: number; json: unknown }) =>
    page.route(url, async (route) => {
      if (route.request().method() !== method) return route.fallback()
      const all = (sent[url] ??= [])
      all.push(route.request().postDataJSON())
      return route.fulfill(body(all.length))
    })
  await say('**/api/v2/snmp-checks/look', 'POST', () => ({ json: LOOK }))
  await say('**/api/v2/snmp-checks/profile', 'POST', () => ({ json: { id: 'my-cooler', name: 'Example UPS', adds_to: false, source: 'id: my-cooler' } }))
  const reads = (metric: string, n: number) => ({ id: metric, name: metric, metric, unit: '', recommend: 'watch', thresholds: null, states: false, built_in: null, reads: [`1.3.6.1.4.1.32473.9.${n}.0`] })
  const hosts = ['ups-hq-b', 'ups-annex-01'].map((name, i) => ({ id: 9001 + i, name, profile: null }))
  await say('**/api/v2/device-profiles/preview', 'POST', () => ({ json: { id: 'my-cooler', name: 'Example UPS', about: '', replaces: false, matches: [], checks: [reads('temperature', 2), reads('mode', 1), reads('other', 8)], hosts, hosts_total: 2, more_possible: false } }))
  await say('**/api/v2/device-profiles/my-cooler', 'PUT', () => ({ json: {} }))
  const offer = (metric: string) => ({ name: metric, params: { part: 'health', metric, instance: '' }, recommend: 'watch', now: '21.3 °C', state: 'ok', value: 21.3, unit: '' })
  await say('**/api/v2/device-profiles/test', 'POST', (n) => (n < 3 ? { json: { ok: true, message: 'Example UPS gave 3 values.', values: ['temperature', 'mode', 'other'].map(offer) } } : { status: 409, json: { error: { code: 'conflict', message: 'The device did not answer.' } } }))
  await page.route('**/api/v2/hosts/900*/services', (route) => {
    if (route.request().method() === 'POST') (sent.services ??= []).push(route.request().postDataJSON())
    return route.fulfill({ json: route.request().method() === 'POST' ? {} : [] })
  })

  await page.goto('/config/snmp-checks')
  await page.getByLabel('MIB files').setInputFiles([
    { name: 'cooler.mib', mimeType: 'text/plain', buffer: Buffer.from(MIB) },
    { name: 'readme.txt', mimeType: 'text/plain', buffer: Buffer.from('Hello') },
  ])
  const read = page.getByRole('list', { name: 'What was read' })
  await expect(read).toContainText('EXAMPLE-COOLER-MIB read: 1 value, 1 trap.')
  await expect(read).toContainText('readme.txt: There is no MIB in this file.')
  await expect(page.getByLabel('MIB', { exact: true })).toHaveValue('EXAMPLE-COOLER-MIB')

  await page.getByLabel('Device', { exact: true }).selectOption({ label: 'ups-hq-b' })
  await page.getByRole('button', { name: 'Ask what it answers' }).click()
  const values = page.getByRole('table', { name: 'Values of ups-hq-b' })
  const row = (name: string) => values.getByRole('row').filter({ hasText: name })
  await expect(row('exCoolerTemperature')).toContainText('21.3 °C')
  await expect(page.getByRole('checkbox', { name: 'Monitor Temperature' })).toBeChecked()
  await expect(row('exCoolerStarts')).toContainText('It only counts up')
  await expect(row('exCoolerStarts').getByRole('checkbox')).toHaveCount(0)
  await expect(page.getByRole('region', { name: 'Traps in this MIB' })).toContainText('It is too warm.')

  await row('exCoolerTemperature').getByRole('button', { name: 'When to alert for Temperature' }).click()
  const limits = page.getByRole('dialog', { name: 'exCoolerTemperature' })
  await limits.getByLabel('Warning at (°C)').fill('28')
  await limits.getByRole('button', { name: 'Done' }).click()
  await expect(row('exCoolerTemperature')).toContainText('Warning at 28 °C')

  // Sentinel does not guess what a word means.
  await page.getByRole('checkbox', { name: 'Monitor Mode' }).check()
  await expect(page.getByRole('button', { name: 'Start monitoring' })).toBeDisabled()
  await row('exCoolerMode').getByRole('button', { name: 'When to alert for Mode' }).click()
  const words = page.getByRole('dialog', { name: 'exCoolerMode' })
  await expect(words.getByRole('button', { name: 'Done' })).toBeDisabled()
  await words.getByLabel('cooling').selectOption('ok')
  await words.getByRole('button', { name: 'Done' }).click()
  await expect(row('exCoolerMode')).toContainText('Critical when “failed”')

  await page.getByRole('button', { name: 'Try on one device first' }).click()
  const trying = page.getByRole('dialog', { name: 'Try Example UPS on a host' })
  await trying.getByRole('button', { name: 'ups-hq-b', exact: true }).click()
  await expect(trying.getByText('Example UPS gave 3 values.')).toBeVisible()
  await trying.getByRole('button', { name: 'Close', exact: true }).last().click()

  await page.getByRole('button', { name: 'Start monitoring' }).click()
  const start = page.getByRole('dialog', { name: 'Monitor 2 values' })
  await start.getByRole('button', { name: 'Start on 2 hosts' }).click()
  const list = start.getByRole('list', { name: 'Hosts' }).getByRole('listitem')
  await expect(list.nth(0)).toContainText('2 services were added.')
  await expect(list.nth(1)).toContainText('The device did not answer.')
  await start.getByRole('button', { name: 'Done' }).click()
  expect(sent.services).toMatchObject([{ kind: 'snmp', params: { metric: 'temperature' } }, { params: { metric: 'mode' } }])
  expect(sent['**/api/v2/snmp-checks/profile']?.at(-1)).toMatchObject({
    checks: [
      { symbol: 'exCoolerTemperature', recommend: 'watch', thresholds: { high: { warning: 28 } } },
      { symbol: 'exCoolerMode', recommend: 'watch', states: [{ state: 'ok' }, { state: 'critical' }] },
    ],
  })

  await page.getByRole('button', { name: '1 file' }).click()
  await page.getByRole('button', { name: 'Delete cooler.mib' }).click()
  await page.getByRole('button', { name: 'Delete file' }).click()
  await expect(page.getByText('None.')).toBeVisible()
})

test('the SNMP tree is searched and a device is asked', async ({ page }) => {
  await page.route('**/tools/snmp', (route) =>
    route.fulfill({ json: { ok: true, message: 'ups-hq-b answered with 1 value.', credential: 'Power', took_ms: 14, more: false, values: [{ oid: '1.3.6.1.2.1.33.1.2.3.0', name: 'UPS-MIB::upsEstimatedMinutesRemaining.0', value: '38', unit: 'minutes', kind: 'number' }] } }),
  )
  await page.goto('/config/snmp-checks/tree')
  await expect(page.getByRole('treeitem', { name: 'sysDescr' })).toBeVisible()
  await page.getByRole('searchbox', { name: 'Search', exact: true }).fill('upsEstimatedMin')
  await page.getByRole('button', { name: /^upsEstimatedMinutesRemaining/ }).click()
  await expect(page.getByRole('region', { name: 'upsEstimatedMinutesRemaining' })).toContainText('UPS-MIB')
  await page.getByRole('searchbox', { name: 'Search', exact: true }).fill('')
  await expect(page.getByRole('treeitem', { name: 'upsEstimatedMinutesRemaining' })).toHaveAttribute('aria-selected', 'true')
  await page.getByRole('combobox', { name: 'Host' }).selectOption({ label: 'ups-hq-b' })
  await page.getByRole('button', { name: 'Get', exact: true }).click()
  await expect(page.getByText('UPS-MIB::upsEstimatedMinutesRemaining.0 = 38 minutes')).toBeVisible()
  await page.getByRole('link', { name: 'Monitor this…' }).click()
  await expect(page.getByLabel('MIB', { exact: true })).toHaveValue('UPS-MIB')
  await expect(page.getByLabel('Device', { exact: true }).locator('option:checked')).toHaveText('ups-hq-b')
})
