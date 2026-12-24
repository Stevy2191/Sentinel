import type { Page } from '@playwright/test'
import { expect, test } from './test'

/** A desk that answers in the browser, because the demo has no Zoho. */
async function fakeDesk(page: Page) {
  const desk = {
    connected: false,
    enabled: true,
    data_center: null as string | null,
    client_id: null as string | null,
    scopes: 'Desk.tickets.ALL,Desk.search.READ',
    not_ready: 'Connect Zoho Desk first.' as string | null,
    paused_until: null,
    last_error: null,
    organization: null,
    contact_email: '',
    open_status: 'Open',
    closed_status: 'Closed',
    wait_from: 'high',
    reuse_hours: 24,
    routes: [],
    otherwise: null,
    fields: [],
  }
  const saved: Array<Record<string, unknown>> = []
  await page.route('**/api/v2/ticketing**', async (route) => {
    const request = route.request()
    const path = new URL(request.url()).pathname.replace(/^.*\/ticketing/, '')
    if (path === '/connect') Object.assign(desk, { connected: true, data_center: 'us', client_id: '1000.ABC', not_ready: 'Choose where tickets go.' })
    else if (path === '' && request.method() === 'PUT') {
      const body = request.postDataJSON() as Record<string, unknown>
      saved.push(body)
      Object.assign(desk, body, { not_ready: null })
    }
    if (path === '/departments') return route.fulfill({ json: [{ id: '11', name: 'Network' }, { id: '12', name: 'Help desk' }] })
    if (path === '/departments/11/people') return route.fulfill({ json: [{ id: '55', name: 'Alex Morgan' }] })
    if (path.endsWith('/people')) return route.fulfill({ json: [] })
    if (path.endsWith('/fields'))
      return route.fulfill({
        json: {
          fields: [
            { id: 'cf_area', name: 'Area' },
            { id: 'cf_kind', name: 'Kind' },
            { id: 'cf_type', name: 'Type' },
          ],
          used: [
            ['Network', 'Wired', 'Incident'],
            ['Network', 'Wireless', 'Request'],
            ['Hardware', 'Printer', 'Incident'],
          ],
        },
      })
    if (path === '/organizations') return route.fulfill({ json: [{ id: '700', name: 'Example' }] })
    if (path === '/test') return route.fulfill({ json: { number: '101', url: 'https://desk.example.org/101' } })
    return route.fulfill({ json: desk })
  })
  return saved
}

test('Zoho Desk is connected, told where tickets go, and tested', async ({ page }) => {
  const saved = await fakeDesk(page)
  await page.goto('/config/integrations')
  await page.getByRole('region', { name: 'Tickets: Zoho Desk' }).getByRole('link', { name: 'Set up' }).click()
  await page.getByRole('button', { name: 'Connect', exact: true }).click()
  const dialog = page.getByRole('dialog', { name: 'Connect Zoho Desk' })
  await expect(dialog).toContainText('Desk.tickets.ALL')
  await dialog.getByLabel('Client ID').fill('1000.ABC')
  await dialog.getByLabel('Client secret').fill('s3cret')
  await dialog.getByLabel(/^Code/).fill('1000.code')
  await dialog.getByRole('button', { name: 'Connect' }).click()
  await expect(dialog).toBeHidden()

  const form = page.getByRole('form', { name: 'Tickets' })
  await expect(form.getByRole('button', { name: /Send a test ticket/ })).toBeDisabled()
  await form.getByRole('button', { name: '+ Rule' }).click()
  const rule = form.getByRole('listitem', { name: 'Rule 1' })
  await rule.getByRole('combobox').first().selectOption({ label: 'Host' })
  await rule.getByRole('button', { name: 'Choose hosts' }).click()
  const hosts = page.getByRole('dialog', { name: 'Hosts' })
  await hosts.getByLabel('Search hosts').fill('core-sw')
  await hosts.getByRole('button', { name: 'core-sw-01' }).click()
  await page.keyboard.press('Escape')
  await rule.getByLabel('Department').selectOption('Network')
  await rule.getByLabel('Person').selectOption('Alex Morgan')
  await rule.getByRole('button', { name: /Fill in fields/ }).click()
  const fields = rule.getByRole('dialog', { name: 'Ticket fields' })
  await fields.getByLabel('Area').selectOption('Network')
  await expect(fields.getByLabel('Kind').locator('optgroup option')).toHaveText(['Printer'])
  await fields.getByLabel('Kind').selectOption('Wired')
  await page.keyboard.press('Escape')
  await expect(rule.getByRole('button', { name: /Area: Network, Kind: Wired/ })).toBeVisible()
  await form.getByLabel('Department').last().selectOption('Help desk')
  const every = form.getByRole('listitem', { name: 'On every ticket' })
  await every.getByRole('button', { name: /Nothing/ }).click()
  await every.getByLabel('Type', { exact: true }).selectOption('Type another…')
  await every.getByLabel('Type, typed').fill('Outage')
  await page.keyboard.press('Escape')
  await form.getByLabel('Contact email').fill('sentinel@example.org')
  await form.getByRole('button', { name: 'Save' }).click()
  await expect(page.getByText('✓ ok')).toBeVisible()
  expect(saved).toHaveLength(1)
  expect(saved[0]).toMatchObject({
    wait_from: 'high',
    routes: [{ when: { kind: 'host', ids: [expect.any(Number)] }, to: { department: { id: '11' }, assignee: { id: '55', name: 'Alex Morgan' }, fields: [{ id: 'cf_area', name: 'Area', value: 'Network' }, { id: 'cf_kind', value: 'Wired' }] } }],
    fields: [{ id: 'cf_type', name: 'Type', value: 'Outage' }],
    otherwise: { department: { id: '12', name: 'Help desk' }, assignee: null },
  })

  await form.getByRole('button', { name: /Send a test ticket/ }).click()
  const send = page.getByRole('dialog', { name: 'Send a test ticket?' })
  await send.getByLabel('Fill it in like').selectOption({ index: 1 })
  const sent = page.waitForRequest('**/ticketing/test')
  await send.getByRole('button', { name: 'Send' }).click()
  expect((await sent).postDataJSON()).toMatchObject({ to: { fields: [{ value: 'Network' }, { value: 'Wired' }] } })
  await expect(form.getByRole('link', { name: /ticket 101/ })).toBeVisible()
})

test('a step of an action opens a ticket', async ({ page }) => {
  await page.goto('/alerting/actions?action=new')
  const action = page.getByRole('form', { name: 'New action' })
  await action.getByLabel('Name').fill('Tickets for the desk')
  const step = action.getByRole('listitem', { name: 'Step 1' })
  await step.getByLabel('Minutes after the problem began').fill('10')
  await step.getByLabel('What to do').selectOption('open a ticket')
  await expect(step.getByRole('button', { name: 'Choose who' })).toBeHidden()
  await action.getByRole('button', { name: 'Save' }).click()
  const row = page.getByRole('list', { name: 'Actions' }).getByRole('button', { name: /Tickets for the desk/ })
  await expect(row).toContainText('A ticket after 10 min')
  await row.click()
  await page.getByRole('form', { name: 'Tickets for the desk' }).getByRole('button', { name: 'Delete…' }).click()
  await page.getByRole('dialog').getByRole('button', { name: 'Delete action' }).click()
  await expect(row).toBeHidden()
})
