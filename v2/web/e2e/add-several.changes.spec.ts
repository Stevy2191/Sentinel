import { expect, test } from './test'

const facts = { vendor: 'Cisco', model: 'C9200L-24P', os: 'IOS XE', version: '17.9', serial: null, name: null, location: null, contact: null }
const none = Object.fromEntries(Object.keys(facts).map((k) => [k, null]))
const ping = { name: 'Ping', kind: 'icmp', params: {} }
const health = (name: string, metric: string, instance = '') => ({ name, kind: 'snmp', params: { part: 'health', metric, instance } })

test('several hosts from a list, reviewed in groups', async ({ page }) => {
  // The tests contact nobody: this is what looking would find.
  await page.route('**/api/v2/hosts/several/look', async (route) => {
    const { address } = route.request().postDataJSON() as { address: string }
    const base = { result: 'found', message: 'It answers.', address, name: null, kind: 'device', profile: null, facts: none, web: null, credential: null, checks: [ping], check_port: null }
    const last = Number(address.split('.').at(-1))
    if (address === 'annex-acc-77') await route.fulfill({ json: { ...base, result: 'unknown', message: 'The name was not found.', address: null, checks: [] } })
    else if (last === 9) await route.fulfill({ json: { ...base, result: 'silent', message: 'Nothing answers at this address.', checks: [] } })
    else if (last > 20) await route.fulfill({ json: base })
    else
      await route.fulfill({
        json: { ...base, name: `annex-sw-${last}`, kind: 'network', profile: { id: 'cisco-ios', name: 'Cisco IOS and IOS XE' }, facts, checks: [ping, health('CPU', 'cpu'), health('Temperature: inlet', 'temperature', '1'), health('Temperature: outlet', 'temperature', '2')] },
      })
  })
  await page.goto('/config/hosts/new')
  await page.getByRole('link', { name: 'Several (paste or CSV)' }).click()
  await page.getByLabel('Your list').fill('10.20.41.1-3\n10.20.41.9\nannex-acc-77\ncore-sw-01\n10.20.41.30\n10.20.41')
  await page.getByRole('button', { name: 'Look at them' }).click()

  const cisco = page.getByRole('region', { name: 'Cisco IOS and IOS XE' })
  await expect(page.getByText('On save: 4 hosts with 13 services. 1 is monitored already and left out.')).toBeVisible()
  await cisco.getByLabel('Temperature').uncheck()
  await expect(page.getByText(/4 hosts with 7 services/)).toBeVisible()

  // What needs a look: a typed address, one that is off, and a mistake.
  const look = page.getByRole('table', { name: 'Need a look' })
  await expect(look.locator('tr')).toHaveCount(3)
  await expect(look).toContainText('10.20.41 is neither an address nor a name.')
  await look.getByLabel('Address of annex-acc-77').fill('10.20.41.7')
  await look.getByRole('button', { name: 'Look' }).click()
  await look.getByRole('button', { name: 'Add with ping only' }).click()
  await expect(look.locator('tr')).toHaveCount(1)

  // A name that is taken stops all of them, and says so.
  await cisco.getByRole('button', { name: 'Show the 4' }).click()
  await cisco.getByLabel('Name of 10.20.41.1', { exact: true }).fill('core-sw-01')
  await page.getByRole('button', { name: 'Add 6 hosts' }).click()
  await expect(page.getByText('Nothing was added yet')).toBeVisible()
  await expect(cisco.getByLabel('Name of 10.20.41.1', { exact: true })).toHaveAttribute('aria-invalid', 'true')
  await cisco.getByLabel('Name of 10.20.41.1', { exact: true }).fill('annex-sw-1')
  await page.getByRole('button', { name: 'Add 6 hosts' }).click()
  await expect(page).toHaveURL('/hosts')
  await expect(page.getByText('6 hosts were added')).toBeVisible()
})
