import { expect, test } from './test'

// One after the other: both add outside services, and the first counts them.
test.describe.configure({ mode: 'default' })

const shot = (page: import('@playwright/test').Page, name: string) => (process.env.SHOTS ? page.screenshot({ path: `${process.env.SHOTS}/${name}.png` }) : undefined)

test('add an outside service, change it and take it off', async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 860 })
  // The demo reaches nobody.
  await page.route('**/api/v2/outside/look', (r) => {
    const { link } = r.request().postDataJSON() as { link: string }
    return r.fulfill({ json: { url: link, state: 'WARNING', says: 'They report: Meetings degraded performance.', parts: ['Meetings', 'Phone', 'Team Chat', 'Webinars', 'Zoom Rooms', 'Website', 'Developer Platform', 'Recordings', 'Calendar'].map((name) => ({ name, state: name === 'Meetings' ? 'WARNING' : 'OK', product: false, edition: null })), regions: [] } })
  })
  await page.goto('/outside')
  await expect(page.getByText('No outside services yet')).toBeVisible()
  await page.getByRole('button', { name: '+ Service' }).click()
  const add = page.getByRole('dialog', { name: 'Add an outside service' })
  await expect(add.getByRole('button', { name: 'Add service' })).toBeDisabled()
  await add.getByLabel('Service', { exact: true }).selectOption('Zoom')
  await expect(add.getByText('They report: Meetings degraded performance.')).toBeVisible()
  await add.getByRole('checkbox', { name: 'Phone' }).check()
  await add.getByRole('searchbox', { name: 'Find a part' }).fill('meet')
  await add.getByRole('checkbox', { name: 'Meetings' }).check()
  await expect(add.getByText('Parts you use (2)')).toBeVisible()
  await expect(add.getByLabel('What Sentinel checks itself')).toHaveValue('https://zoom.us/')
  await add.getByLabel('What needs it here').fill('Meetings')
  await shot(page, 'outside-add')
  await add.getByRole('button', { name: 'Add service' }).click()
  const row = page.getByRole('table', { name: 'Outside services' }).getByRole('row').filter({ hasText: 'Zoom' })
  await expect(row).toContainText('Not known yet')
  await expect(row).toContainText('zoom.us')

  await page.getByRole('button', { name: '+ Service' }).click()
  await add.getByLabel('Service', { exact: true }).selectOption('Another service…')
  await add.getByLabel('Name').fill('Provider A')
  await add.getByRole('button', { name: 'Add service' }).click()
  await expect(add.getByRole('alert').or(add.getByText('Enter a web page or an address to check, or choose a status page.')).first()).toBeVisible()
  await add.getByLabel('What Sentinel checks itself').fill('198.51.100.1')
  await add.getByRole('button', { name: 'Add service' }).click()
  const line = page.getByRole('row').filter({ hasText: 'Provider A' })
  await expect(line).toContainText('No open status feed')

  // Kept apart from people's own hosts, but still found.
  await page.goto('/hosts?q=Provider%20A')
  await expect(page.getByText('No host matches')).toBeVisible()
  await expect(page.getByRole('main').getByRole('link', { name: 'Outside services' })).toHaveAttribute('href', '/outside')
  await page.goto('/services?q=zoom.us')
  await expect(page.getByText('No service matches')).toBeVisible()
  await page.goto('/')
  await expect(page.getByRole('region', { name: 'In short' })).toContainText(/Outside services\d of 2 OK/)
  await page.keyboard.press('/')
  await page.getByRole('combobox', { name: 'Search for' }).fill('provider a')
  await page.getByRole('option', { name: /Provider A.*198\.51\.100\.1/ }).click()
  await expect(page.getByRole('navigation', { name: 'Pages' }).getByRole('link', { name: 'Outside services' })).toHaveAttribute('aria-current', 'page')
  await page.getByRole('link', { name: 'Outside service', exact: true }).click()

  await line.getByRole('button', { name: 'Edit Provider A' }).click()
  const edit = page.getByRole('dialog', { name: 'Provider A' })
  await edit.getByLabel('What needs it here').fill('Everything outside')
  await edit.getByRole('button', { name: 'Save' }).click()
  await expect(line).toContainText('Everything outside')
  await line.getByRole('button', { name: 'Edit Provider A' }).click()
  await edit.getByRole('button', { name: 'Take off this page' }).click()
  await expect(line).toHaveCount(0)
  await page.goto('/hosts?q=Provider%20A')
  await expect(page.getByRole('table', { name: 'Hosts' }).getByRole('link', { name: 'Provider A' })).toBeVisible()
  await page.goto('/outside')
  await row.getByRole('link', { name: 'Zoom', exact: true }).click()
  await expect(page.getByText('Vendor status').first()).toBeVisible()
})

test('Webex: one edition, whole products and regions', async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 1000 })
  const products = ['Collaboration Control Hub', 'Webex App', 'Webex Calling', 'Webex Meetings']
  await page.route('**/api/v2/outside/look', (r) =>
    r.fulfill({
      json: {
        url: 'https://status.webex.com/index.json',
        state: 'OK',
        says: 'They report no trouble.',
        parts: [
          ...products.flatMap((name) => [
            { name, state: 'OK', product: true, edition: 'commercial' },
            { name: `${name}: Sign in`, state: 'OK', product: false, edition: 'commercial' },
          ]),
          { name: 'Webex Calling (FedRAMP)', state: 'OK', product: true, edition: 'government' },
        ],
        regions: ['N. America (West)', 'N. America (East)', 'South America', 'Canada', 'EMEA', 'APAC', 'ANZ'],
      },
    }),
  )
  await page.goto('/outside')
  await page.getByRole('button', { name: '+ Service' }).click()
  const add = page.getByRole('dialog', { name: 'Add an outside service' })
  await add.getByLabel('Service', { exact: true }).selectOption('Webex')
  const parts = add.getByRole('group', { name: /Parts you use/ })
  await expect(parts.getByRole('checkbox')).toHaveCount(4)
  await parts.getByRole('checkbox', { name: 'Webex Calling' }).check()
  await add.getByRole('searchbox', { name: 'Find a part' }).fill('app: sign')
  await parts.getByRole('checkbox', { name: 'Webex App: Sign in' }).check()
  await add.getByRole('searchbox', { name: 'Find a part' }).fill('')
  await expect(parts.getByRole('checkbox')).toHaveCount(5)
  await add.getByRole('checkbox', { name: 'N. America (West)' }).check()
  await expect(add.getByText('Regions you use (1)')).toBeVisible()
  await shot(page, 'outside-webex')
  const sent = page.waitForRequest((r) => r.method() === 'POST' && r.url().endsWith('/api/v2/outside'))
  await add.getByRole('button', { name: 'Add service' }).click()
  expect((await sent).postDataJSON()).toMatchObject({
    feed: { parts: ['Webex Calling', 'Webex App: Sign in'], edition: 'commercial', regions: ['N. America (West)'] },
  })
  const row = page.getByRole('row').filter({ hasText: 'Webex' })
  await expect(row).toContainText('Not known yet')

  // The same lists later, with what was chosen.
  const edit = page.getByRole('dialog', { name: 'Webex' })
  await row.getByRole('button', { name: 'Edit Webex' }).click()
  await expect(edit.getByText('Parts you use (2)')).toBeVisible()
  await expect(edit.getByRole('checkbox', { name: 'Webex App: Sign in' })).toBeChecked()
  await expect(edit.getByRole('checkbox', { name: 'N. America (West)' })).toBeChecked()
  await expect(edit.getByLabel('Edition')).toHaveValue('commercial')
  await edit.getByRole('checkbox', { name: 'Webex Meetings', exact: true }).check()
  await edit.getByRole('checkbox', { name: 'Webex App: Sign in' }).uncheck()
  await edit.getByRole('checkbox', { name: 'Canada' }).check()
  await edit.getByLabel('What needs it here').fill('Phones and meetings')
  await shot(page, 'outside-edit')
  await edit.getByRole('button', { name: 'Save' }).click()
  await expect(edit).toBeHidden()
  await expect(row).toContainText('Phones and meetings')

  // A part that the vendor took off its page can be taken away.
  products.splice(products.indexOf('Webex Meetings'), 1)
  await row.getByRole('button', { name: 'Edit Webex' }).click()
  const gone = edit.getByRole('checkbox', { name: 'Webex Meetings (no longer on their page)' })
  await expect(gone).toBeChecked()
  await expect(edit.getByRole('checkbox', { name: 'Canada' })).toBeChecked()
  await shot(page, 'outside-edit-gone')
  await gone.uncheck()
  await edit.getByRole('button', { name: 'Save' }).click()
  await expect(edit).toBeHidden()

  // A page that cannot be read changes nothing.
  await page.route('**/api/v2/outside/look', (r) => r.fulfill({ status: 422, json: { error: { code: 'invalid', message: 'Some fields need attention.', fields: { link: 'The page takes too long to answer.' } } } }))
  await row.getByRole('button', { name: 'Edit Webex' }).click()
  await expect(edit.getByRole('alert')).toContainText('The page takes too long to answer. The parts you use stay as they are.')
  await shot(page, 'outside-edit-unread')
  await edit.getByLabel('What needs it here').fill('Phones')
  await edit.getByRole('button', { name: 'Save' }).click()
  await expect(edit).toBeHidden()
  await row.getByRole('link', { name: 'Webex', exact: true }).click()
  await page.getByRole('link', { name: 'Vendor status' }).first().click()
  await expect(page.getByRole('heading', { name: 'Vendor status', level: 1 })).toBeVisible()
  const check = (await (await page.request.get(`/api/v2${new URL(page.url()).pathname}`)).json()) as { params: unknown }
  expect(check.params).toEqual({ url: 'https://status.webex.com/index.json', parts: ['Webex Calling'], edition: 'commercial', regions: ['N. America (West)', 'Canada'] })
  // It belongs to the outside services, in the menu too.
  await expect(page.getByRole('navigation', { name: 'Pages', exact: true }).locator('[aria-current=page]')).toHaveText(/^Outside services/)
})
